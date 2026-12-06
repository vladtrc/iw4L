use super::lit_draw_method::{
    MapPrimaryLightTypes, SpotShadowMapLights, SunShadowMapPresent, SunShadowUnmatchedLights,
};
use super::retained_list::{FxDrawLane, StaticDrawLane, SunShadowCasterPlan, XModelDrawLane};
use super::spot_shadow_casters::SpotShadowCasterPlan;
use super::tess::{smodel::SmodelGpuPlan, world::WorldDrawGpuPlan, xmodel::XModelDrawPlan};
use crate::prepare::scene::{smodel_geom_cache::LodRampDvar, world::WorldScene};
use frame::collections::HashMap;
use glam::prelude::*;
use std::sync::Arc;

use super::command_context::LightAttenuationBind;

use super::TechType;
use super::material_runtime::{
    MaterialGenerationId, PreparedMaterialTable, RuntimeCodeSources, RuntimeMaterialCatalog,
    RuntimeProgramPort, RuntimeProgramRegistry, SurfaceSamplerInputs,
};
use super::retained_list::{RetainedDrawItem, RetainedDrawKind};
use render_frame::PackedFrontendLists;
pub use render_frame::{
    FrameProduct, FrameProductKind, FrameProductStatus, FrameProductsSnapshot, MissingProductCause,
    ProductTarget, RenderFocusFrame, SpotShadowFrameSlot,
};

type FrameProductFields<'a> = (
    u64,
    &'a str,
    u32,
    Option<&'a str>,
    &'a str,
    Option<u16>,
    Option<bool>,
    Option<u32>,
    u32,
);

pub struct DistortionSettings {
    pub enabled: bool,
}

impl Default for DistortionSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColourDrawMethod {
    #[default]
    Standard,
    Fullbright,
    DebugMaterial,
}

impl ColourDrawMethod {
    pub const fn tech_type(self) -> TechType {
        match self {
            Self::Standard => TechType(lighting_iw4::GFX_DRAW_METHOD_LIT_BEGIN),
            Self::Fullbright => TechType(4),
            Self::DebugMaterial => TechType(0x2e),
        }
    }

    pub const fn emissive_tech_type(self) -> TechType {
        match self {
            Self::Standard => TechType(5),
            Self::Fullbright => TechType(4),
            Self::DebugMaterial => TechType(0x2e),
        }
    }
}

pub(crate) fn product_log_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("IW4L_PRODUCT_LOG").is_some())
}

#[derive(Default)]
pub struct ProbeCensusRuntime {
    previous: Option<String>,
}

impl ProbeCensusRuntime {
    pub fn update(
        &mut self,
        frame_state: &frame::FrameState,
        frontend: &crate::RenderFrontendState,
    ) {
        if !product_log_enabled() || !frame_state.in_match() {
            return;
        }
        let colour = frontend
            .render_frame_products
            .product(FrameProductKind::Colour);
        if colour.ordered_draws.is_empty() {
            return;
        }
        let line = probe_index_census_line(&colour.ordered_draws);
        if self.previous.as_ref() == Some(&line) {
            return;
        }
        self.previous = Some(line.clone());
        diag::warn!(World, "{line}");
    }
}

fn probe_index_census_line(draws: &[RetainedDrawItem]) -> String {
    let mut world = std::collections::BTreeMap::<u8, usize>::new();
    let mut smodel = std::collections::BTreeMap::<u8, usize>::new();
    let mut fpv = std::collections::BTreeMap::<u8, usize>::new();
    let mut xmodel = std::collections::BTreeMap::<u8, usize>::new();
    let mut packed_ne_bound = 0usize;
    for draw in draws {
        let fields = dpvs_iw4::unpack(dpvs_iw4::GfxDrawSurf { packed: draw.key });
        let packed = fields.reflection_probe_index;
        let hist = match draw.kind {
            RetainedDrawKind::World { .. } => &mut world,
            RetainedDrawKind::Smodel { .. } => &mut smodel,
            RetainedDrawKind::XModel { .. }
                if fields.object_id == super::tess::xmodel::XMODEL_OBJECT_ID_VIEWMODEL =>
            {
                &mut fpv
            }
            RetainedDrawKind::XModel { .. } => &mut xmodel,
            RetainedDrawKind::CodeMesh { .. }
            | RetainedDrawKind::ParticleCloud { .. }
            | RetainedDrawKind::MarkMesh { .. }
            | RetainedDrawKind::Glass { .. } => {
                continue;
            }
        };
        let bound = draw.surface_samplers.reflection_probe.map(|id| id.0);
        if bound != Some(packed) {
            packed_ne_bound = packed_ne_bound.saturating_add(1);
        }
        *hist.entry(packed).or_default() += 1;
    }
    format!(
        "probe index census: world={} smodel={} fpv={} xmodel_other={} packed_ne_bound={packed_ne_bound} (zero names cube 0, not absence)",
        format_probe_hist(&world),
        format_probe_hist(&smodel),
        format_probe_hist(&fpv),
        format_probe_hist(&xmodel),
    )
}

fn format_probe_hist(hist: &std::collections::BTreeMap<u8, usize>) -> String {
    let n: usize = hist.values().sum();
    let zero = hist.get(&0).copied().unwrap_or(0);
    let body = hist
        .iter()
        .map(|(index, count)| format!("{index}:{count}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!("n={n} zero={zero} {{{body}}}")
}

pub use render_anim::RenderFocus;

const PRODUCT_BANKS: usize = 3;

#[derive(Debug)]
pub struct RenderFrameProducts {
    pub frame_id: u64,
    pub camera_world: usize,
    pub view_origin: Vec3,
    banks: [Arc<FrameProductsSnapshot>; PRODUCT_BANKS],
    write: usize,
    published: usize,

    world_run_revision: u64,

    pub last_bank_new: u8,
}

impl Default for RenderFrameProducts {
    fn default() -> Self {
        Self {
            frame_id: 0,
            camera_world: 0,
            view_origin: Vec3::ZERO,
            banks: [
                Arc::new(FrameProductsSnapshot::empty()),
                Arc::new(FrameProductsSnapshot::empty()),
                Arc::new(FrameProductsSnapshot::empty()),
            ],
            write: 0,
            published: 0,
            world_run_revision: 0,
            last_bank_new: 0,
        }
    }
}

impl RenderFrameProducts {
    pub fn product(&self, kind: FrameProductKind) -> &FrameProduct {
        self.banks[self.published].product(kind)
    }

    pub fn published(&self) -> Arc<FrameProductsSnapshot> {
        Arc::clone(&self.banks[self.published])
    }

    fn begin_fill(&mut self) {
        let a = (self.published + 1) % PRODUCT_BANKS;
        let b = (self.published + 2) % PRODUCT_BANKS;
        self.write = if Arc::strong_count(&self.banks[a]) == 1 {
            a
        } else {
            b
        };
        self.last_bank_new = 0;
        if Arc::strong_count(&self.banks[self.write]) > 1 {
            self.banks[self.write] = Arc::new(FrameProductsSnapshot::empty());
            self.last_bank_new = 1;
        }
        let snap = Arc::get_mut(&mut self.banks[self.write]).expect("write bank is unique");
        snap.frame_id = 0;
        snap.focus = None;
    }

    fn adopt(&mut self, product: &mut FrameProduct) {
        Arc::get_mut(&mut self.banks[self.write])
            .expect("write bank is unique")
            .swap_product(product);
    }

    fn set_world_run_surfs(&mut self, surfs: &[u16]) {
        let same_as_published = self.banks[self.published].world_run_surfs.as_slice() == surfs;
        if !same_as_published {
            self.world_run_revision = self.world_run_revision.wrapping_add(1);
        }
        let snap = Arc::get_mut(&mut self.banks[self.write]).expect("write bank is unique");
        if snap.world_run_surfs.as_slice() != surfs {
            snap.world_run_surfs.clear();
            snap.world_run_surfs.extend_from_slice(surfs);
        }
        snap.world_run_revision = self.world_run_revision;
    }

    fn set_focus(&mut self, focus: Option<RenderFocusFrame>) {
        Arc::get_mut(&mut self.banks[self.write])
            .expect("write bank is unique")
            .focus = focus;
    }

    fn finish_fill(&mut self) {
        if let Some(snap) = Arc::get_mut(&mut self.banks[self.write]) {
            snap.frame_id = self.frame_id;
        }
        self.published = self.write;
    }
}

#[derive(Clone, Debug)]
pub struct ExtractedRenderFrameProducts(pub Arc<FrameProductsSnapshot>);

impl Default for ExtractedRenderFrameProducts {
    fn default() -> Self {
        Self(Arc::new(FrameProductsSnapshot::empty()))
    }
}

#[derive(Clone, Debug, Default)]
pub struct MaterialGeneration {
    pub catalog: Arc<RuntimeMaterialCatalog>,
    pub programs: RuntimeProgramRegistry,

    pub prepared: Arc<PreparedMaterialTable>,

    pub postfx: super::RuntimePostFxResources,

    pub blood: Option<super::RuntimeBloodMaterial>,
}

#[derive(Clone, Debug, Default)]
pub struct MaterialFrameInputs {
    pub(crate) material_bindings: Option<asset_material::PreparedMaterialBindings>,
    pub code_sources: RuntimeCodeSources,

    pub view_origin: Vec3,

    pub float_time: f32,

    pub clip_from_world: Option<Mat4>,

    pub view_from_world: Option<Mat4>,

    pub clip_from_view: Option<Mat4>,

    pub outdoor: Option<super::MapOutdoor>,

    pub viewmodel_clip_from_world: Option<Mat4>,

    pub viewmodel_near: Option<f32>,

    pub sun_shadow: Option<super::SunShadowForcedFrame>,

    pub spot_receivers: Vec<Option<render_frame::SpotShadowReceiver>>,

    pub portal: Option<render_frame::PortalView>,
    pub world_cameras: Vec<Option<render_frame::WorldCamera>>,
    pub world_fog_colors: Vec<[f32; 4]>,
}

pub(crate) fn admit_material_generation(
    catalog: Arc<RuntimeMaterialCatalog>,
    programs: RuntimeProgramRegistry,
    profile: asset_core::RuntimeProfile,
) -> MaterialGeneration {
    let prepared = PreparedMaterialTable::from_catalog(&catalog, |pass, vertex_type| {
        programs
            .port_for(pass, vertex_type)
            .map(RuntimeProgramPort::admitted_facts)
    });
    let postfx = super::build_runtime_postfx(&catalog, &prepared, &programs);
    let blood = super::build_runtime_blood(&catalog, &prepared, &programs, profile)
        .inspect_err(|cause| diag::warn!(World, "blood material admission: RED cause={cause:?}"))
        .ok();
    MaterialGeneration {
        catalog,
        prepared: Arc::new(prepared),
        programs,
        postfx,
        blood,
    }
}

#[derive(Debug, Default)]
struct ProductBindPersist {
    generation: MaterialGenerationId,
    compact_seen: HashMap<LogicalInputKey, u32>,
    compact_remap: Vec<u32>,
    compacted: bool,
    compact_tech: Vec<TechType>,
    last_refusals: Vec<render_frame::FrameMaterialRefusal>,
    last_mask: u64,
    last_has_codemesh: bool,
    last_world_pretess_id: u64,
    last_sun_near_n: usize,
}

impl ProductBindPersist {
    fn prepare(&mut self, generation: MaterialGenerationId) {
        self.generation = generation;
    }

    fn remember_compacted(&mut self, product: &FrameProduct) {
        self.compact_tech.clone_from(&product.draw_tech);
        self.last_refusals.clone_from(&product.material_refusals);
        self.last_mask = product.code_sampler_mask;
        self.last_has_codemesh = product.has_codemesh;
        self.last_world_pretess_id = product.world_pretess_id;
        self.last_sun_near_n = product.sun_near_n;
        self.compacted = true;
    }

    fn restore_compacted(&self, product: &mut FrameProduct, previous: &FrameProduct) -> bool {
        if !self.compacted || previous.ordered_draws.len() != self.compact_tech.len() {
            return false;
        }
        product.ordered_draws.clone_from(&previous.ordered_draws);
        product.draw_tech.clone_from(&self.compact_tech);
        product.code_sampler_mask = self.last_mask;
        product.material_refusals.clone_from(&self.last_refusals);
        product.has_codemesh = self.last_has_codemesh;
        product.world_pretess_id = self.last_world_pretess_id;
        product.sun_near_n = self.last_sun_near_n;
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CameraFillStamp {
    static_membership: u64,
    xmodel_membership: u64,
    fx_membership: u64,
    xmodel_payload: u64,
    fx_payload: u64,
    catalog: u64,
    colour_tech: u8,
    emissive_tech: u8,
    dfog: bool,
    sun_present: super::SunShadowReceivers,
    distortion_enabled: bool,
    distortion_sort_key: Option<u32>,
    light_types_id: u64,
    spot_lights_id: u64,
}

impl CameraFillStamp {
    fn composition_eq(self, other: Self) -> bool {
        self.static_membership == other.static_membership
            && self.xmodel_membership == other.xmodel_membership
            && self.fx_membership == other.fx_membership
            && self.catalog == other.catalog
            && self.colour_tech == other.colour_tech
            && self.emissive_tech == other.emissive_tech
            && self.dfog == other.dfog
            && self.sun_present == other.sun_present
            && self.distortion_enabled == other.distortion_enabled
            && self.distortion_sort_key == other.distortion_sort_key
            && self.light_types_id == other.light_types_id
            && self.spot_lights_id == other.spot_lights_id
    }

    fn payload_eq(self, other: Self) -> bool {
        self.xmodel_payload == other.xmodel_payload && self.fx_payload == other.fx_payload
    }

    fn digest(self) -> u64 {
        let mut id = super::list::CONTENT_ID_SEED;
        super::list::mix_content_id(&mut id, self.static_membership);
        super::list::mix_content_id(&mut id, self.xmodel_membership);
        super::list::mix_content_id(&mut id, self.fx_membership);
        super::list::mix_content_id(&mut id, self.catalog);
        super::list::mix_content_id(&mut id, u64::from(self.colour_tech));
        super::list::mix_content_id(&mut id, u64::from(self.emissive_tech));
        super::list::mix_content_id(&mut id, u64::from(self.dfog));
        super::list::mix_content_id(&mut id, u64::from(self.sun_present.present));
        for word in self.sun_present.unmatched.0 {
            super::list::mix_content_id(&mut id, word);
        }
        super::list::mix_content_id(&mut id, u64::from(self.distortion_enabled));
        super::list::mix_content_id(
            &mut id,
            self.distortion_sort_key.map_or(0, |k| u64::from(k) + 1),
        );
        super::list::mix_content_id(&mut id, self.light_types_id);
        super::list::mix_content_id(&mut id, self.spot_lights_id);
        id
    }
}

fn light_types_id(types: &[u8]) -> u64 {
    let mut id = super::list::CONTENT_ID_SEED;
    super::list::mix_content_bytes(&mut id, types);
    id
}

fn world_pretess_id(product: &FrameProduct) -> u64 {
    expanded_world_pretess_id(product, &[])
}

pub(crate) fn expanded_world_pretess_id(product: &FrameProduct, run_surfs: &[u16]) -> u64 {
    let mut id = super::list::CONTENT_ID_SEED;
    for draw in &product.ordered_draws {
        let RetainedDrawKind::World {
            surf, run, run_off, ..
        } = draw.kind
        else {
            continue;
        };
        super::list::mix_content_id(&mut id, u64::from(surf));
        super::list::mix_content_id(&mut id, u64::from(run));
        super::list::mix_content_id(&mut id, u64::from(run_off));
        super::list::mix_content_id(&mut id, draw.key);
        mix_surface_sampler_inputs(&mut id, draw.surface_samplers);
        let members = run.max(1);
        for offset in 0..members {
            let member = if run <= 1 {
                surf
            } else {
                match run_surfs.get(run_off as usize + usize::from(offset)) {
                    Some(&s) => s,
                    None => u16::MAX,
                }
            };
            super::list::mix_content_id(&mut id, u64::from(member));
        }
    }
    id
}

fn mix_surface_sampler_inputs(id: &mut u64, samplers: SurfaceSamplerInputs) {
    let encode = |value: Option<u8>| value.map_or(0, |value| u64::from(value) + 1);
    super::list::mix_content_id(id, encode(samplers.reflection_probe.map(|value| value.0)));
    super::list::mix_content_id(id, encode(samplers.primary_lightmap.map(|value| value.0)));
    super::list::mix_content_id(id, encode(samplers.secondary_lightmap.map(|value| value.0)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct LogicalInputKey {
    material_id: Option<render_material::MaterialAssetId>,
    material_rank: u32,
    packed: u64,
    tech: u8,
    kind_tag: u8,
    a: u32,
    b: u32,
}

fn logical_input_key(draw: &RetainedDrawItem, tech: TechType) -> LogicalInputKey {
    let (kind_tag, a, b) = match draw.kind {
        RetainedDrawKind::World {
            surf, run, run_off, ..
        } => (0, u32::from(surf) | (u32::from(run) << 16), run_off),
        RetainedDrawKind::Smodel {
            placement,
            surface,
            lighting_handle,
            ..
        } => (1, placement, surface ^ lighting_handle.rotate_left(16)),
        RetainedDrawKind::XModel {
            surface, object_id, ..
        } => (2, surface, u32::from(object_id)),
        RetainedDrawKind::CodeMesh {
            draw,
            arg_count,
            viewmodel,
            ..
        } => (3, draw, u32::from(arg_count) | (u32::from(viewmodel) << 8)),
        RetainedDrawKind::ParticleCloud { draw, .. } => (4, draw, 0),
        RetainedDrawKind::MarkMesh { draw, .. } => (5, draw, 0),
        RetainedDrawKind::Glass {
            draw,
            lighting_handle,
            ..
        } => (6, draw, lighting_handle),
    };
    LogicalInputKey {
        material_id: draw.material_id,
        material_rank: draw.material_rank,
        packed: draw.key,
        tech: tech.0,
        kind_tag,
        a,
        b,
    }
}

fn fill_vis_in_place(buf: &mut Vec<u8>, n: usize) {
    if buf.len() != n {
        buf.clear();
        buf.resize(n, 0);
    } else {
        buf.fill(0);
    }
}

fn apply_payload_update(product: &mut FrameProduct, persist: &mut ProductBindPersist) -> bool {
    let merged_len = product.ordered_draws.len();
    if persist.compacted && persist.compact_remap.len() == merged_len {
        let expect = persist.compact_tech.len();
        let mut filled = 0usize;
        for (input, &compact) in persist.compact_remap.iter().enumerate() {
            let slot = compact as usize;
            if slot != filled {
                continue;
            }
            let Some(src) = product.ordered_draws.get(input).copied() else {
                return false;
            };
            let Some(dst) = product.ordered_draws.get_mut(slot) else {
                return false;
            };
            *dst = src;
            filled += 1;
        }
        if filled == expect {
            product.ordered_draws.truncate(persist.compact_tech.len());
            product.draw_tech.clone_from(&persist.compact_tech);
            product.code_sampler_mask = persist.last_mask;
            product.material_refusals.clone_from(&persist.last_refusals);
            product.has_codemesh = persist.last_has_codemesh;
            product.world_pretess_id = persist.last_world_pretess_id;
            product.sun_near_n = persist.last_sun_near_n;
            return true;
        }
    }
    false
}

#[derive(Clone, Copy)]
struct ProductTechniquePolicy<'a> {
    base: TechType,
    light_types: &'a [u8],
    dfog: bool,
    remap_lit: bool,
    sun_shadow_map: super::SunShadowReceivers,
    spot_shadowed: &'a [u8],
}

impl ProductTechniquePolicy<'_> {
    fn keep_colour(self, draw: &RetainedDrawItem, catalog: &RuntimeMaterialCatalog) -> bool {
        let Self {
            base,
            remap_lit,
            light_types,
            dfog,
            sun_shadow_map,
            spot_shadowed,
        } = self;
        let tech = if remap_lit {
            super::colour_lit_technique(
                base,
                draw.key,
                light_types,
                dfog,
                sun_shadow_map,
                spot_shadowed,
            )
        } else {
            base
        };
        !super::material_runtime::resolve_material_technique(
            catalog,
            render_material::MaterialDrawKey::new(draw.key, draw.material_rank)
                .with_material_id(draw.material_id),
            tech,
        )
        .is_ok_and(|(_, technique)| technique.flags & 1 != 0)
    }
}

struct ProductListWriter<'a> {
    product: &'a mut FrameProduct,
    persist: &'a mut ProductBindPersist,
    catalog: &'a RuntimeMaterialCatalog,
    prepared: &'a PreparedMaterialTable,
}

impl ProductListWriter<'_> {
    fn apply_camera(
        &mut self,
        generation_id: MaterialGenerationId,
        policy: ProductTechniquePolicy<'_>,
        target: ProductTarget,
        composition_digest: u64,
        reuse_compact: bool,
    ) {
        let tech_type = policy.base;
        let product = &mut *self.product;
        let persist = &mut *self.persist;
        if reuse_compact && apply_payload_update(product, persist) {
            product.generation_id = generation_id;
            product.list_digest = composition_digest;
            product.status = FrameProductStatus::Ready { tech_type, target };
            return;
        }
        self.fill(generation_id, policy, target, composition_digest);
    }

    fn compact(&mut self, policy: ProductTechniquePolicy<'_>) {
        let product = &mut *self.product;
        let persist = &mut *self.persist;
        let catalog = self.catalog;
        let prepared = self.prepared;
        let ProductTechniquePolicy {
            base: tech_type,
            light_types,
            dfog,
            remap_lit,
            sun_shadow_map,
            spot_shadowed,
        } = policy;
        persist.compact_seen.clear();
        persist.compact_seen.reserve(product.ordered_draws.len());
        persist.compact_remap.clear();
        persist.compact_remap.reserve(product.ordered_draws.len());
        product.draw_tech.clear();
        product.draw_tech.reserve(product.ordered_draws.len());
        product.code_sampler_mask = 0;
        product.material_refusals.clear();
        product.has_codemesh = false;

        let input_len = product.ordered_draws.len();
        let input_near_n = product.sun_near_n.min(input_len);
        let split_sun = input_near_n > 0 && input_near_n < input_len;
        let mut output_near_n = input_near_n;
        let mut output = 0;
        for input in 0..input_len {
            if split_sun && input == input_near_n {
                output_near_n = output;
                persist.compact_seen.clear();
            }
            let draw = product.ordered_draws[input];
            let draw_tech = if product.kind() == FrameProductKind::Light {
                let index = dpvs_iw4::GfxDrawSurf { packed: draw.key }.scene_light_index();
                let light_type = light_types.get(usize::from(index)).copied().unwrap_or(0);
                TechType(lighting_iw4::additional_light_tech_type(
                    light_type,
                    spot_shadowed.contains(&index),
                ))
            } else if remap_lit
                && tech_type.0 == lighting_iw4::GFX_DRAW_METHOD_LIT_BEGIN
                && render_material::resolve_sorted_material(
                    catalog,
                    render_material::MaterialDrawKey::new(draw.key, draw.material_rank)
                        .with_material_id(draw.material_id),
                )
                .is_ok_and(|material| material.draw_rules.unlit_sky)
            {
                TechType(asset_iw4::TECHNIQUE_UNLIT as u8 + u8::from(dfog))
            } else if remap_lit {
                super::colour_lit_technique(
                    tech_type,
                    draw.key,
                    light_types,
                    dfog,
                    sun_shadow_map,
                    spot_shadowed,
                )
            } else {
                tech_type
            };
            let key = logical_input_key(&draw, draw_tech);
            if let Some(&compact) = persist.compact_seen.get(&key) {
                persist.compact_remap.push(compact);
                continue;
            }
            let material_key = render_material::MaterialDrawKey::new(draw.key, draw.material_rank)
                .with_material_id(draw.material_id);
            let mask =
                match super::draw_code_sampler_mask(catalog, prepared, material_key, draw_tech) {
                    Ok(mask) => mask,
                    Err(cause) => {
                        product
                            .material_refusals
                            .push(render_frame::FrameMaterialRefusal {
                                key: material_key,
                                tech_type: draw_tech,
                                cause,
                            });
                        persist.compact_seen.insert(key, u32::MAX);
                        persist.compact_remap.push(u32::MAX);
                        continue;
                    }
                };
            let compact = u32::try_from(output).unwrap_or(u32::MAX);
            persist.compact_seen.insert(key, compact);
            persist.compact_remap.push(compact);
            product.ordered_draws[output] = draw;
            product.draw_tech.push(draw_tech);
            product.code_sampler_mask |= mask;
            product.has_codemesh |= matches!(draw.kind, RetainedDrawKind::CodeMesh { .. });
            output += 1;
        }
        product.ordered_draws.truncate(output);
        if input_near_n > 0 {
            product.sun_near_n = if split_sun { output_near_n } else { output };
        }
    }

    fn fill(
        &mut self,
        generation_id: MaterialGenerationId,
        policy: ProductTechniquePolicy<'_>,
        target: ProductTarget,
        composition_digest: u64,
    ) {
        let tech_type = policy.base;
        self.product.generation_id = generation_id;
        self.product.list_digest = composition_digest;
        self.compact(policy);
        self.product.world_pretess_id = world_pretess_id(self.product);
        self.persist.remember_compacted(self.product);
        self.product.status = FrameProductStatus::Ready { tech_type, target };
    }
    fn fill_dlight(
        &mut self,
        colour: &FrameProduct,
        inputs: &FrameAssemblyInputs,
        scene: Option<&crate::prepare::scene::world::WorldScene>,
        gfx: Option<&render_scene::GfxScene>,
        world_run_surfs: &[u16],
        policy: ProductTechniquePolicy<'_>,
    ) {
        let light = &mut *self.product;
        let persist = &mut *self.persist;

        light.begin_fill(COLOUR_MISSING);
        persist.prepare(inputs.catalog_generation);
        if inputs.primary_lights.len() <= inputs.map_light_n {
            return;
        }
        for (i, dlight) in inputs
            .primary_lights
            .iter()
            .enumerate()
            .skip(inputs.map_light_n)
        {
            let Ok(index) = u8::try_from(i) else {
                continue;
            };
            for draw in &colour.ordered_draws {
                if super::dlight_receivers::dlight_receiver_keep(
                    draw,
                    dlight.origin,
                    dlight.radius,
                    scene,
                    gfx,
                    world_run_surfs,
                ) {
                    let mut row = *draw;
                    row.key = super::with_scene_light_index(draw.key, index);
                    light.ordered_draws.push(row);
                }
            }
        }
        self.apply_camera(
            colour.generation_id,
            policy,
            ProductTarget::Core3dViewColour,
            dlight_list_digest(colour.list_digest, inputs),
            false,
        );
    }
}

pub(crate) fn frame_product_kind_for_camera_region(region: Option<u8>) -> Option<FrameProductKind> {
    match region {
        Some(asset_iw4::CAMERA_REGION_EMISSIVE) => Some(FrameProductKind::Emissive),
        Some(asset_iw4::CAMERA_REGION_NONE) => None,
        Some(asset_iw4::CAMERA_REGION_LIT_OPAQUE)
        | Some(asset_iw4::CAMERA_REGION_LIT_TRANS)
        | Some(asset_iw4::CAMERA_REGION_DEPTH_HACK)
        | None => Some(FrameProductKind::Colour),
        Some(_) => Some(FrameProductKind::Colour),
    }
}

fn merge_draw_lanes(out: &mut Vec<RetainedDrawItem>, lanes: [&[RetainedDrawItem]; 3]) {
    out.clear();
    out.reserve(lanes.iter().map(|lane| lane.len()).sum());
    let mut cursors = [0usize; 3];
    while let Some(lane_index) = next_merge_lane(lanes, &cursors) {
        out.push(lanes[lane_index][cursors[lane_index]]);
        cursors[lane_index] += 1;
    }
}

fn next_merge_lane(lanes: [&[RetainedDrawItem]; 3], cursors: &[usize; 3]) -> Option<usize> {
    let mut next: Option<(usize, (u64, u32))> = None;
    for (lane_index, lane) in lanes.iter().enumerate() {
        let Some(item) = lane.get(cursors[lane_index]) else {
            continue;
        };
        let key = (
            item.key,
            super::retained_list::retained_draw_order_tie(&item.kind),
        );
        if next.is_none_or(|(_, best)| key < best) {
            next = Some((lane_index, key));
        }
    }
    next.map(|(lane_index, _)| lane_index)
}

fn overlay_compact_from_lanes(
    dest: &mut [RetainedDrawItem],
    compact_remap: &[u32],
    lanes: [&[RetainedDrawItem]; 3],
    keep: impl Fn(&RetainedDrawItem) -> bool,
) -> bool {
    let expect = dest.len();
    let mut cursors = [0usize; 3];
    let mut filled = 0usize;
    let mut remap = compact_remap.iter();
    while let Some(lane_index) = next_merge_lane(lanes, &cursors) {
        let item = lanes[lane_index][cursors[lane_index]];
        cursors[lane_index] += 1;
        if !keep(&item) {
            continue;
        }
        let Some(&compact) = remap.next() else {
            return false;
        };
        let Ok(slot) = usize::try_from(compact) else {
            return false;
        };
        if slot != filled {
            continue;
        }
        let Some(dst) = dest.get_mut(filled) else {
            return false;
        };
        *dst = item;
        filled += 1;
    }
    remap.next().is_none() && filled == expect
}

fn overlay_filter_from_lanes(
    dest: &mut [RetainedDrawItem],
    lanes: [&[RetainedDrawItem]; 3],
    keep: impl Fn(&RetainedDrawItem) -> bool,
) -> bool {
    let expect = dest.len();
    let mut filled = 0usize;
    let mut cursors = [0usize; 3];
    while let Some(lane_index) = next_merge_lane(lanes, &cursors) {
        let item = lanes[lane_index][cursors[lane_index]];
        cursors[lane_index] += 1;
        if keep(&item) {
            let Some(dst) = dest.get_mut(filled) else {
                return false;
            };
            *dst = item;
            filled += 1;
        }
    }
    filled == expect
}

fn distortion_sort_keep(draw: &RetainedDrawItem, sort_key: u32) -> bool {
    u32::from(dpvs_iw4::unpack(dpvs_iw4::GfxDrawSurf { packed: draw.key }).primary_sort_key)
        == sort_key
}

fn commit_compacted_payload(
    product: &mut FrameProduct,
    persist: &mut ProductBindPersist,
    generation_id: MaterialGenerationId,
    composition_digest: u64,
    tech_type: TechType,
    target: ProductTarget,
) {
    product.ordered_draws.truncate(persist.compact_tech.len());
    product.draw_tech.clone_from(&persist.compact_tech);
    product.code_sampler_mask = persist.last_mask;
    product.material_refusals.clone_from(&persist.last_refusals);
    product.has_codemesh = persist.last_has_codemesh;
    product.world_pretess_id = persist.last_world_pretess_id;
    product.sun_near_n = persist.last_sun_near_n;
    product.generation_id = generation_id;
    product.list_digest = composition_digest;
    product.status = FrameProductStatus::Ready { tech_type, target };
}

#[derive(Debug, Default)]
pub struct FrameAssemblyInputs {
    pub frame_id: u64,

    pub catalog_generation: MaterialGenerationId,
    pub inv_image_height: Option<f32>,
    pub dfog: bool,

    pub primary_lights: Vec<lighting_iw4::GfxLightPack>,

    pub map_light_n: usize,
    pub attenuation: Vec<LightAttenuationBind>,
    pub local_light_bindings: Vec<render_material::CompiledConstantOverlay>,
    pub reflection_probe_sh: Vec<Option<[[f32; 4]; 3]>>,
    pub smodel_lighting_sh: std::sync::Arc<Vec<Option<[[f32; 4]; 3]>>>,
    pub xmodel_lighting_base: u32,
    pub xmodel_lighting_sh: std::sync::Arc<Vec<Option<[[f32; 4]; 3]>>>,
}

pub fn open_frame_products(
    fx: &render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    scene_state: &render_scene::RenderSceneState,
) {
    let generation = &frontend.material_generation;
    let lighting = scene_state.model_lighting_atlas.as_ref();
    let dfog = frontend.draw_method_dfog;
    let primary_lights = &frontend.map_primary_lights;
    let smodel_plan = frontend.smodel_gpu_plan.as_ref();
    let model_lighting = frontend.world_model_lighting_cache.as_ref();
    let fx_dlights = &fx.host_fx_dlights;
    let prepared = &scene_state.prepared_scene_view;
    let inputs = &mut frontend.frame_assembly_inputs;
    let spot_casters = &mut frontend.spot_shadow_caster_plan;
    let spot_lights = &mut frontend.spot_shadow_map_lights;
    let mat_frame = &mut frontend.material_frame_inputs;
    spot_casters.clear_frame();
    spot_lights.0.clear();
    mat_frame.spot_receivers.clear();
    inputs.frame_id = perf::frames::open_index();
    inputs.catalog_generation = generation.catalog.generation_id();
    inputs.inv_image_height = lighting.and_then(|lighting| {
        lighting_iw4::model_lighting_inv_image_height(lighting.dims.image_height)
    });
    inputs.dfog = dfog.0;
    inputs.primary_lights.clear();
    inputs.attenuation.clear();
    inputs.local_light_bindings.clear();
    inputs.reflection_probe_sh.clear();
    inputs.smodel_lighting_sh = smodel_plan
        .map(|plan| plan.lighting_sh.clone())
        .unwrap_or_else(|| Arc::new(Vec::new()));
    (inputs.xmodel_lighting_base, inputs.xmodel_lighting_sh) = model_lighting
        .map(|cache| cache.lighting_sh())
        .unwrap_or_else(|| (0, Arc::new(Vec::new())));
    inputs
        .reflection_probe_sh
        .extend_from_slice(&primary_lights.reflection_probe_sh);
    inputs
        .primary_lights
        .extend_from_slice(&primary_lights.lights);
    inputs
        .attenuation
        .extend_from_slice(&primary_lights.attenuation);
    inputs.map_light_n = inputs.primary_lights.len();
    if let Some(dynamic) = primary_lights.dynamic {
        let view = prepared.eye.to_array();
        let slots: Vec<lighting_iw4::SceneDlight> = fx_dlights
            .scene
            .iter()
            .copied()
            .map(|light| lighting_iw4::SceneDlight { light, used: false })
            .collect();
        let mut extra = [lighting_iw4::omni_light_pack([0.0; 3], 1.0, [0.0; 3]);
            lighting_iw4::R_DLIGHT_BACKEND_MAX];
        let planes = if prepared.ready && !prepared.frustum_planes.is_empty() {
            Some(prepared.frustum_planes.as_slice())
        } else {
            None
        };
        let n = lighting_iw4::append_scene_dlights_to_backend(
            &slots,
            view,
            lighting_iw4::R_DLIGHT_LIMIT_DEFAULT,
            true,
            planes,
            &mut extra,
        );
        for mut light in extra.iter().take(n).copied() {
            light.falloff_image_width = dynamic.falloff_image_width;
            light.lmap_lookup_start = dynamic.lmap_lookup_start;
            inputs.primary_lights.push(light);
            inputs.attenuation.push(dynamic.attenuation);
        }
    }
    let generation_id = inputs.catalog_generation;
    if mat_frame
        .material_bindings
        .as_ref()
        .is_none_or(|bindings| bindings.generation_id() != generation_id)
    {
        mat_frame.material_bindings = Some(asset_material::compile_material_bindings(
            &generation.catalog,
        ));
    }
    let bindings = mat_frame
        .material_bindings
        .as_ref()
        .expect("current material bindings");
    for (index, light) in inputs.primary_lights.iter().enumerate() {
        let pack = primary_lights
            .overrides
            .get(index)
            .copied()
            .unwrap_or_else(super::command_context::MaterialLightOverrides::default);
        let light_inputs = asset_material::MaterialLocalLightInputs {
            light_type: light.light_type,
            direction: light.direction,
            origin: light.origin,
            radius: light.radius,
            cos_outer: light.cos_outer,
            overrides: pack,
        };
        inputs.local_light_bindings.push(
            bindings
                .prepare_local_light(
                    &generation.catalog,
                    (index != 0).then_some(&light_inputs),
                    mat_frame.view_origin,
                    mat_frame.float_time,
                )
                .expect("local-light generation correlated"),
        );
    }
}

const COLOUR_MISSING: MissingProductCause = MissingProductCause::MissingFrontendEmitter;
const SUN_MISSING: MissingProductCause = MissingProductCause::MissingSunShadowProducer;
const SPOT_MISSING: MissingProductCause = MissingProductCause::MissingSpotShadowProducer;

#[derive(Debug)]
pub struct CameraProducts {
    colour: FrameProduct,
    emissive: FrameProduct,
    distortion: FrameProduct,
    light: FrameProduct,
    colour_persist: ProductBindPersist,
    emissive_persist: ProductBindPersist,
    light_persist: ProductBindPersist,
    last_fill: Option<CameraFillStamp>,
}

impl Default for CameraProducts {
    fn default() -> Self {
        Self {
            colour: FrameProduct::missing(FrameProductKind::Colour),
            emissive: FrameProduct::missing(FrameProductKind::Emissive),
            distortion: FrameProduct::missing(FrameProductKind::Distortion),
            light: FrameProduct::missing(FrameProductKind::Light),
            colour_persist: ProductBindPersist::default(),
            emissive_persist: ProductBindPersist::default(),
            light_persist: ProductBindPersist::default(),
            last_fill: None,
        }
    }
}

#[derive(Debug)]
pub struct SunProduct {
    product: FrameProduct,
    persist: ProductBindPersist,
    last_stamp: Option<SunPackStamp>,
    last_packed: Option<Arc<[PackedFrontendLists; 2]>>,
}

impl Default for SunProduct {
    fn default() -> Self {
        Self {
            product: FrameProduct::missing(FrameProductKind::SunShadow),
            persist: ProductBindPersist::default(),
            last_stamp: None,
            last_packed: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SunPackStamp {
    membership: u64,
    catalog: u64,
    world_verts: u32,
    world_range_n: usize,
    smodel_range_n: usize,
    xmodel_topology: u64,
    xmodel_range_n: usize,
}

impl SunPackStamp {
    fn digest(self) -> u64 {
        let mut id = super::list::CONTENT_ID_SEED;
        super::list::mix_content_id(&mut id, self.membership);
        super::list::mix_content_id(&mut id, self.catalog);
        super::list::mix_content_id(&mut id, u64::from(self.world_verts));
        super::list::mix_content_id(&mut id, self.world_range_n as u64);
        super::list::mix_content_id(&mut id, self.smodel_range_n as u64);
        super::list::mix_content_id(&mut id, self.xmodel_topology);
        super::list::mix_content_id(&mut id, self.xmodel_range_n as u64);
        id
    }
}

fn caster_membership(draws: &[RetainedDrawItem], sun_near_n: usize) -> u64 {
    let mut id = super::list::CONTENT_ID_SEED;
    super::list::mix_content_id(&mut id, sun_near_n as u64);
    super::list::mix_content_id(&mut id, draws.len() as u64);
    for item in draws {
        super::retained_list::mix_draw_membership(&mut id, item);
    }
    id
}

fn try_reuse_sun_pack(
    product: &mut FrameProduct,
    persist: &mut ProductBindPersist,
    last_stamp: Option<SunPackStamp>,
    stamp: SunPackStamp,
    last_packed: &Option<Arc<[PackedFrontendLists; 2]>>,
    generation_id: MaterialGenerationId,
) -> bool {
    if last_stamp != Some(stamp) {
        return false;
    }
    let Some(packed) = last_packed.clone() else {
        return false;
    };
    if !apply_payload_update(product, persist) {
        return false;
    }
    product.generation_id = generation_id;
    product.list_digest = stamp.digest();
    product.sun_packed = Some(packed);
    product.status = FrameProductStatus::Ready {
        tech_type: TechType(super::SUN_SHADOW_CASTER_TECH),
        target: ProductTarget::SunShadowFallbackAtlas,
    };
    true
}

#[derive(Debug)]
pub struct SpotProduct {
    product: FrameProduct,
    persist: ProductBindPersist,
    last_stamp: Option<SpotFillStamp>,
    last_pack_id: Option<u64>,
    last_packed: Vec<Arc<PackedFrontendLists>>,
}

impl Default for SpotProduct {
    fn default() -> Self {
        Self {
            product: FrameProduct::missing(FrameProductKind::SpotShadow),
            persist: ProductBindPersist::default(),
            last_stamp: None,
            last_pack_id: None,
            last_packed: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SpotFillStamp {
    membership: u64,
    catalog: u64,
    slot_n: usize,
}

impl SpotFillStamp {
    fn digest(self) -> u64 {
        let mut id = super::list::CONTENT_ID_SEED;
        super::list::mix_content_id(&mut id, self.membership);
        super::list::mix_content_id(&mut id, self.catalog);
        super::list::mix_content_id(&mut id, self.slot_n as u64);
        id
    }
}

fn try_reuse_spot_compact(
    product: &mut FrameProduct,
    persist: &mut ProductBindPersist,
    last_stamp: Option<SpotFillStamp>,
    stamp: SpotFillStamp,
    generation_id: MaterialGenerationId,
) -> bool {
    if last_stamp != Some(stamp) {
        return false;
    }
    if !apply_payload_update(product, persist) {
        return false;
    }
    product.generation_id = generation_id;
    product.list_digest = stamp.digest();
    product.status = FrameProductStatus::Ready {
        tech_type: TechType(super::SUN_SHADOW_CASTER_TECH),
        target: ProductTarget::SpotShadowMaps,
    };
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct SunStaticCacheKey {
    generation_id: MaterialGenerationId,
    cell_vis_world: usize,
    planes_hash: u64,
    eye: [u32; 3],
    pretess_enabled: bool,
    smc_revision: u64,
}

#[derive(Default)]
pub(crate) struct StaticSunCasters {
    partitions: Option<[super::SunShadowCasterPlan; 2]>,
    visibility_counts: [usize; 4],
    cache_key: Option<SunStaticCacheKey>,
    cached_partitions: Option<[super::SunShadowCasterPlan; 2]>,
}

pub(crate) fn bake_static_sun_shadow_casters_into(
    frontend: &crate::RenderFrontendState,
    casters: &mut super::SunShadowCasterPlan,
    staged: &mut StaticSunCasters,
    sun_staging: &mut super::SunShadowStaging,
) {
    let _static = perf::span!("static_sun", "iw4l.render");
    let generation = &frontend.material_generation;
    let frame = &frontend.material_frame_inputs;
    let scene = frontend.world_scene.as_ref();
    let world_plan = frontend.world_draw_gpu_plan.as_ref();
    let smodel_plan = frontend.smodel_gpu_plan.as_ref();
    let lod_ramp = &frontend.lod_ramp_dvar;
    let smc_cache = frontend.world_static_model_cache.as_ref();
    let pretess = &frontend.pretess_dvar;
    let smodel_lighting = frontend.world_smodel_lighting.as_ref();
    let camera_view = frame.view_from_world;
    staged.partitions = None;
    let super::SunShadowStaging {
        surface_vis: sun_surface_vis,
        smodel_vis: sun_smodel_vis,
        frustum_draw_msb: sun_frustum_draw_msb,
        draw_cell_n: sun_draw_cell_n,
    } = sun_staging;
    let (Some(sun_frame), Some(scene), Some(world_plan), Some(smodel_plan)) =
        (frame.sun_shadow, scene, world_plan, smodel_plan)
    else {
        return;
    };
    if let Some(cull) = scene.cull.as_ref() {
        let surf_n = cull.surface_materials.len();
        let smodel_n = cull.smodel_vis.len().max(cull.dpvs.smodel_bounds.len());
        fill_vis_in_place(&mut sun_surface_vis[0], surf_n);
        fill_vis_in_place(&mut sun_surface_vis[1], surf_n);
        fill_vis_in_place(&mut sun_smodel_vis[0], smodel_n);
        fill_vis_in_place(&mut sun_smodel_vis[1], smodel_n);
        *sun_draw_cell_n = 0;
        let planes0 = sun_frame.partitions[0].clip_planes;
        let planes1 = sun_frame.partitions[1].clip_planes;
        let lod_origin_eye = camera_view.map(|view| view.inverse().transform_point3(Vec3::ZERO));
        let eye_bits = lod_origin_eye.map_or([0u32; 3], |e| {
            [e.x.to_bits(), e.y.to_bits(), e.z.to_bits()]
        });
        let mut planes_hash: u64 = 0xcbf29ce484222325;
        for plane in planes0.as_slice().iter().chain(planes1.as_slice().iter()) {
            for &v in plane {
                planes_hash ^= u64::from(v.to_bits());
                planes_hash = planes_hash.wrapping_mul(0x100000001b3);
            }
        }
        let cache_key = SunStaticCacheKey {
            generation_id: generation.catalog.generation_id(),
            cell_vis_world: cull.cell_vis_world,
            planes_hash,
            eye: eye_bits,
            pretess_enabled: pretess.enabled,
            smc_revision: smc_cache.map_or(0, |c| c.content_revision()),
        };
        if staged.cache_key == Some(cache_key)
            && let Some(cached) = staged.cached_partitions.as_ref()
        {
            staged.partitions = Some(cached.clone());
            return;
        }
        let (dpvs, surface_base, surface_count, smodel_base) = if cull.cell_vis_world == 0 {
            (&cull.dpvs, 0, surf_n, 0)
        } else {
            let Some(layer) = cull
                .atlas_layers
                .iter()
                .find(|layer| layer.world == cull.cell_vis_world)
            else {
                return;
            };
            (
                &layer.dpvs,
                layer.surface_base,
                layer.surface_count,
                layer.smodel_base,
            )
        };
        let cell_vis = cull.cell_vis.as_slice();
        let cell_vis_all = cull.cell_vis_all;
        let (surf_near, surf_far) = sun_surface_vis.split_at_mut(1);
        let (smodel_near, smodel_far) = sun_smodel_vis.split_at_mut(1);
        let (msb_near, msb_far) = sun_frustum_draw_msb.split_at_mut(1);

        let buckets = super::retained_list::SmodelBucketBakeSrc {
            pretess_enable: pretess.enabled,
            cache: smc_cache,
            lighting: smodel_lighting,
        };
        let mut bsp_ids = std::mem::take(&mut casters.bsp_ids);
        let mut smodel_ids = std::mem::take(&mut casters.smodel_ids);
        let mut bsp_ids_far = std::mem::take(&mut casters.bsp_ids_far);
        let mut smodel_ids_far = std::mem::take(&mut casters.smodel_ids_far);
        let catalog = &generation.catalog;
        let ramp = lod_ramp.args();

        // Each partition owns its visibility -> LOD -> bake chain. Only the
        // final merge needs both results; intermediate joins serialize the chains.
        let bake_partition = |planes: &[[f32; 4]],
                              surface_vis: &mut Vec<u8>,
                              smodel_vis: &mut Vec<u8>,
                              frustum_msb: &mut Vec<u32>,
                              bsp_ids: &mut Vec<u16>,
                              smodel_ids: &mut Vec<u16>| {
            let ramp = ramp.clone();
            let (_, draw_cells) = crate::prepare::scene::cull::add_world_surfaces_frustum_only(
                dpvs,
                planes,
                cell_vis,
                cell_vis_all,
                &mut surface_vis[surface_base..surface_base + surface_count],
                &mut smodel_vis[smodel_base..],
                frustum_msb,
            );
            if let Some(eye) = lod_origin_eye {
                dpvs_iw4::cull_smodel_sun_shadow_vis(
                    smodel_vis,
                    &smodel_plan.shadow_draw_insts,
                    eye.to_array(),
                    ramp.scale_last,
                );
            }
            let plan = super::retained_list::SunShadowBake::new(
                cull,
                &smodel_plan.shadow_draw_insts,
                world_plan,
                smodel_plan,
                catalog,
                buckets,
            )
            .bake(
                Some(surface_vis),
                Some(smodel_vis),
                lod_origin_eye,
                ramp,
                bsp_ids,
                smodel_ids,
            );
            (plan, draw_cells)
        };
        // Already executing on the frame compute pool; join the two fixed
        // partitions directly instead of allocating job and result vectors.
        let ((near, draw0), (far, draw1)) = rayon::join(
            || {
                bake_partition(
                    planes0.as_slice(),
                    &mut surf_near[0],
                    &mut smodel_near[0],
                    &mut msb_near[0],
                    &mut bsp_ids,
                    &mut smodel_ids,
                )
            },
            || {
                bake_partition(
                    planes1.as_slice(),
                    &mut surf_far[0],
                    &mut smodel_far[0],
                    &mut msb_far[0],
                    &mut bsp_ids_far,
                    &mut smodel_ids_far,
                )
            },
        );
        *sun_draw_cell_n = draw0.max(draw1);
        casters.bsp_ids = bsp_ids;
        casters.smodel_ids = smodel_ids;
        casters.bsp_ids_far = bsp_ids_far;
        casters.smodel_ids_far = smodel_ids_far;
        if casters.generation_id != generation.catalog.generation_id() {
            staged.visibility_counts = [
                sun_surface_vis[0].iter().filter(|&&b| b != 0).count(),
                sun_surface_vis[1].iter().filter(|&&b| b != 0).count(),
                sun_smodel_vis[0].iter().filter(|&&b| b != 0).count(),
                sun_smodel_vis[1].iter().filter(|&&b| b != 0).count(),
            ];
        }
        staged.cache_key = Some(cache_key);
        staged.cached_partitions = Some([near.clone(), far.clone()]);
        staged.partitions = Some([near, far]);
    }
}

fn bake_sun_shadow_casters(
    frame_assembly_inputs: &FrameAssemblyInputs,
    material_generation: &MaterialGeneration,
    sun_shadow: &Option<super::SunShadowForcedFrame>,
    portal: &Option<render_frame::PortalView>,
    xmodel_draw_plan: &XModelDrawPlan,
    static_sun_casters: &mut StaticSunCasters,
    sun_shadow_caster_plan: &mut SunShadowCasterPlan,
    sun_shadow_map_present: &mut SunShadowMapPresent,
) {
    let inputs = frame_assembly_inputs;
    let generation = material_generation;

    let xmodel_plan = Some(xmodel_draw_plan);
    let staged = static_sun_casters;
    let casters = sun_shadow_caster_plan;
    let present = sun_shadow_map_present;
    present.0 = false;
    let Some([mut near, mut far]) = staged.partitions.take() else {
        return;
    };
    let Some(sun_frame) = *sun_shadow else {
        return;
    };
    let planes0 = sun_frame.partitions[0].clip_planes;
    let planes1 = sun_frame.partitions[1].clip_planes;
    let gen_changed = casters.generation_id != inputs.catalog_generation;
    near.bsp_ids = std::mem::take(&mut casters.bsp_ids);
    near.smodel_ids = std::mem::take(&mut casters.smodel_ids);
    near.bsp_ids_far = std::mem::take(&mut casters.bsp_ids_far);
    near.smodel_ids_far = std::mem::take(&mut casters.smodel_ids_far);
    let (mut ordered0, mut ordered1) = super::retained_list::merge_sun_shadow_caster_partitions(
        &mut near,
        &mut far,
        xmodel_plan,
        &generation.catalog,
        [planes0.as_slice(), planes1.as_slice()],
        portal.as_ref(),
    );
    if let Some(portal) = portal.as_ref() {
        ordered0.retain(|item| portal.camera_sun_caster(&item.kind));
        ordered1.retain(|item| portal.camera_sun_caster(&item.kind));
    }
    let sun_near_n = ordered0.len();
    ordered0.extend(ordered1);
    *casters = near;
    casters.sun_near_n = sun_near_n;
    casters.items = ordered0;
    casters.world_eligible = casters.world_eligible.saturating_add(far.world_eligible);
    casters.world_missing_key = casters
        .world_missing_key
        .saturating_add(far.world_missing_key);
    casters.smodel_eligible = casters.smodel_eligible.saturating_add(far.smodel_eligible);
    casters.smodel_excluded = casters.smodel_excluded.saturating_add(far.smodel_excluded);
    casters.smodel_missing_key = casters
        .smodel_missing_key
        .saturating_add(far.smodel_missing_key);
    casters.xmodel_eligible = casters.xmodel_eligible.saturating_add(far.xmodel_eligible);
    casters.xmodel_skipped_viewmodel = casters
        .xmodel_skipped_viewmodel
        .saturating_add(far.xmodel_skipped_viewmodel);
    casters.xmodel_missing_key = casters
        .xmodel_missing_key
        .saturating_add(far.xmodel_missing_key);
    casters.smodel_bucket_flush_n = casters
        .smodel_bucket_flush_n
        .saturating_add(far.smodel_bucket_flush_n);
    casters.smodel_bucket_rigid_n = casters
        .smodel_bucket_rigid_n
        .saturating_add(far.smodel_bucket_rigid_n);
    casters.smodel_bucket_skinned_n = casters
        .smodel_bucket_skinned_n
        .saturating_add(far.smodel_bucket_skinned_n);
    casters.smodel_bucket_cached_n = casters
        .smodel_bucket_cached_n
        .saturating_add(far.smodel_bucket_cached_n);
    casters.smodel_bucket_unread_n = casters
        .smodel_bucket_unread_n
        .saturating_add(far.smodel_bucket_unread_n);
    casters.smodel_bucket_consume_n = casters
        .smodel_bucket_consume_n
        .saturating_add(far.smodel_bucket_consume_n);
    casters.smodel_bucket_context_refused_n = casters
        .smodel_bucket_context_refused_n
        .saturating_add(far.smodel_bucket_context_refused_n);
    casters.cutout_plus23 = casters.cutout_plus23.saturating_add(far.cutout_plus23);
    casters.cutout_missing_key = casters
        .cutout_missing_key
        .saturating_add(far.cutout_missing_key);
    casters.cutout_empty_ib = casters.cutout_empty_ib.saturating_add(far.cutout_empty_ib);
    casters.cutout_custom0 = casters.cutout_custom0.saturating_add(far.cutout_custom0);
    casters
        .smodel_pretess_indices
        .extend(far.smodel_pretess_indices);

    if gen_changed {
        diag::info!(
            World,
            "sun-shadow casters: world eligible={} missing_key={} smodel eligible={} excluded={} missing_key={} drawn_items={} vis0={} vis1={} smodel_vis0={} smodel_vis1={} near_n={}",
            casters.world_eligible,
            casters.world_missing_key,
            casters.smodel_eligible,
            casters.smodel_excluded,
            casters.smodel_missing_key,
            casters.items.len(),
            staged.visibility_counts[0],
            staged.visibility_counts[1],
            staged.visibility_counts[2],
            staged.visibility_counts[3],
            casters.sun_near_n,
        );
    }

    present.0 = !casters.items.is_empty();
}

fn execute_sun_product(
    frame_assembly_inputs: &FrameAssemblyInputs,
    material_generation: &MaterialGeneration,
    sun_shadow: &Option<super::SunShadowForcedFrame>,
    static_draw_lane: &StaticDrawLane,
    map_primary_light_types: &MapPrimaryLightTypes,
    world_draw_gpu_plan: &Option<WorldDrawGpuPlan>,
    xmodel_draw_plan: &XModelDrawPlan,
    smodel_gpu_plan: &Option<SmodelGpuPlan>,
    sun_shadow_map_present: &SunShadowMapPresent,
    sun_shadow_caster_plan: &mut SunShadowCasterPlan,
    sun_product: &mut SunProduct,
) {
    let inputs = frame_assembly_inputs;
    let generation = material_generation;

    let retained = static_draw_lane;
    let lights = map_primary_light_types;
    let world_plan = world_draw_gpu_plan.as_ref();
    let xmodel_plan = xmodel_draw_plan;
    let smodel_plan = smodel_gpu_plan.as_ref();
    let present = sun_shadow_map_present;
    let casters = sun_shadow_caster_plan;
    let SunProduct {
        product,
        persist,
        last_stamp,
        last_packed,
    } = sun_product;
    product.begin_fill(SUN_MISSING);
    persist.prepare(inputs.catalog_generation);
    if !present.0 {
        return;
    }
    let light_types = lights.types.as_slice();
    let (_, _, _, _, world_run_surfs) = retained.draws();

    let (Some(_), Some(world_plan), Some(smodel_plan)) = (*sun_shadow, world_plan, smodel_plan)
    else {
        return;
    };
    if casters.items.is_empty() {
        return;
    }
    let xmodel_ranges = xmodel_plan.range_rows();
    let world_ranges = world_plan.surface_ranges();
    let world_verts = world_plan.world_vertex_count;
    let smodel_ranges = smodel_plan.surface_ranges();
    let xmodel_topology = xmodel_plan.topology_revision;

    product.ordered_draws = std::mem::take(&mut casters.items);
    product.sun_near_n = casters.sun_near_n;
    let stamp = SunPackStamp {
        membership: caster_membership(&product.ordered_draws, product.sun_near_n),
        catalog: inputs.catalog_generation.get(),
        world_verts,
        world_range_n: world_ranges.len(),
        smodel_range_n: smodel_ranges.len(),
        xmodel_topology,
        xmodel_range_n: xmodel_ranges.len(),
    };
    if try_reuse_sun_pack(
        product,
        persist,
        *last_stamp,
        stamp,
        last_packed,
        retained.generation_id,
    ) {
        return;
    }
    ProductListWriter {
        product,
        persist,
        catalog: &generation.catalog,
        prepared: &generation.prepared,
    }
    .fill(
        retained.generation_id,
        ProductTechniquePolicy {
            base: TechType(super::SUN_SHADOW_CASTER_TECH),
            light_types,
            dfog: inputs.dfog,
            remap_lit: false,
            sun_shadow_map: super::SunShadowReceivers::NONE,
            spot_shadowed: &[],
        },
        ProductTarget::SunShadowFallbackAtlas,
        stamp.digest(),
    );
    {
        let sun = &mut *product;
        let near_n = sun.sun_near_n.min(sun.ordered_draws.len());
        let draws = sun.ordered_draws.as_slice();

        let [packed0, packed1] =
            frame::workers::compute_map(vec![&draws[..near_n], &draws[near_n..]], |draws| {
                let packed_draws = draws
                    .iter()
                    .map(crate::assemble::PackDraw::from)
                    .collect::<Vec<_>>();
                crate::pack_sun_shadow_frontend(
                    &packed_draws,
                    world_run_surfs,
                    world_ranges,
                    world_verts,
                    smodel_ranges,
                    xmodel_ranges,
                )
            })
            .try_into()
            .expect("two sun pack partitions");
        sun.sun_packed = Some(Arc::new([packed0, packed1]));
    }
    *last_packed = product.sun_packed.clone();
    *last_stamp = Some(stamp);
}

fn bake_spot_shadow_casters(
    frame_assembly_inputs: &FrameAssemblyInputs,
    material_generation: &MaterialGeneration,
    static_draw_lane: &StaticDrawLane,
    world_draw_gpu_plan: &Option<WorldDrawGpuPlan>,
    xmodel_draw_plan: &XModelDrawPlan,
    smodel_gpu_plan: &Option<SmodelGpuPlan>,
    lod_ramp_dvar: &LodRampDvar,
    spot_shadow_caster_plan: &mut SpotShadowCasterPlan,
    spot_shadow_map_lights: &mut SpotShadowMapLights,
    portal: &Option<render_frame::PortalView>,
    spot_receivers: &mut Vec<Option<render_frame::SpotShadowReceiver>>,
    world_scene: &Option<WorldScene>,
    scene_state: &render_scene::RenderSceneState,
) {
    let inputs = frame_assembly_inputs;
    let generation = material_generation;
    let retained = static_draw_lane;
    let world_plan = world_draw_gpu_plan.as_ref();
    let xmodel_plan = Some(xmodel_draw_plan);
    let smodel_plan = smodel_gpu_plan.as_ref();
    let lod_ramp = lod_ramp_dvar;
    let spot_occ = &scene_state.spot_shadow_occupancy;
    let host_gfx = Some(&scene_state.host_gfx_scene);
    let prepared = Some(&scene_state.prepared_scene_view);
    let sm_enable = &scene_state.sm_enable;
    let sm_sun_enable = &scene_state.sm_sun_enable;
    let spot_casters = spot_shadow_caster_plan;
    let spot_lights = spot_shadow_map_lights;

    let Some(world) = world_scene.as_ref() else {
        spot_casters.clear_frame();
        spot_lights.0.clear();
        spot_receivers.clear();
        return;
    };
    let (retained_items, _, _, _, world_run_surfs) = retained.draws();
    super::spot_shadow_casters::fill_spot_shadow_caster_plan(
        spot_casters,
        spot_occ,
        host_gfx.map(|g| &g.scene),
        world,
        prepared,
        xmodel_plan,
        &generation.catalog,
        retained_items,
        world_run_surfs,
        world_plan.map(|p| p.surface_ranges()).unwrap_or(&[]),
        world_plan.map(|p| p.world_vertex_count).unwrap_or(0),
        smodel_plan.map(|p| p.surface_ranges()).unwrap_or(&[]),
        smodel_plan,
        lod_ramp.args(),
        inputs.frame_id as u32,
        sm_enable.enabled,
        sm_sun_enable.enabled,
        portal.as_ref(),
    );
    spot_lights.0 = spot_casters.shadowed_light_indices();
    *spot_receivers = spot_casters.receivers_by_light_index();
}

fn execute_spot_product(
    frame_assembly_inputs: &FrameAssemblyInputs,
    material_generation: &MaterialGeneration,
    static_draw_lane: &StaticDrawLane,
    map_primary_light_types: &MapPrimaryLightTypes,
    spot_shadow_caster_plan: &mut SpotShadowCasterPlan,
    spot_product: &mut SpotProduct,
) {
    let inputs = frame_assembly_inputs;
    let generation = material_generation;
    let retained = static_draw_lane;
    let lights = map_primary_light_types;
    let spot_casters = spot_shadow_caster_plan;
    let SpotProduct {
        product,
        persist,
        last_stamp,
        last_pack_id,
        last_packed,
    } = spot_product;
    product.begin_fill(SPOT_MISSING);
    persist.prepare(inputs.catalog_generation);
    let spot_ready = spot_casters.packed.iter().any(|packed| !packed.is_empty());
    if !spot_ready {
        return;
    }
    let light_types = lights.types.as_slice();

    product.ordered_draws = std::mem::take(&mut spot_casters.items);
    let stamp = SpotFillStamp {
        membership: caster_membership(&product.ordered_draws, 0),
        catalog: inputs.catalog_generation.get(),
        slot_n: spot_casters.packed.len(),
    };
    if try_reuse_spot_compact(product, persist, *last_stamp, stamp, retained.generation_id) {
        product.spot_slots =
            spot_casters.adopt_frame_slots(&persist.compact_remap, last_pack_id, last_packed);
        return;
    }
    ProductListWriter {
        product,
        persist,
        catalog: &generation.catalog,
        prepared: &generation.prepared,
    }
    .fill(
        retained.generation_id,
        ProductTechniquePolicy {
            base: TechType(super::SUN_SHADOW_CASTER_TECH),
            light_types,
            dfog: inputs.dfog,
            remap_lit: false,
            sun_shadow_map: super::SunShadowReceivers::NONE,
            spot_shadowed: &[],
        },
        ProductTarget::SpotShadowMaps,
        stamp.digest(),
    );
    product.spot_slots =
        spot_casters.adopt_frame_slots(&persist.compact_remap, last_pack_id, last_packed);
    *last_stamp = Some(stamp);
}

fn execute_camera_products(
    frame_assembly_inputs: &FrameAssemblyInputs,
    static_draw_lane: &StaticDrawLane,
    xmodel_draw_lane: &XModelDrawLane,
    fx_draw_lane: &FxDrawLane,
    colour_draw_method: &ColourDrawMethod,
    distortion_settings: &DistortionSettings,
    material_generation: &MaterialGeneration,
    map_primary_light_types: &MapPrimaryLightTypes,
    world_scene: &Option<WorldScene>,
    sun_shadow_map_present: bool,
    sun_shadow_unmatched_lights: &SunShadowUnmatchedLights,
    spot_shadow_map_lights: &SpotShadowMapLights,
    render_frame_products: &RenderFrameProducts,
    camera_products: &mut CameraProducts,
    scene_state: &render_scene::RenderSceneState,
) {
    let _post_execute = perf::span!("post_execute", "iw4l.render");
    let inputs = frame_assembly_inputs;
    let retained = static_draw_lane;
    let xmodel_lane = xmodel_draw_lane;
    let fx_lane = fx_draw_lane;
    let draw_method = colour_draw_method;
    let generation = material_generation;
    let lights = map_primary_light_types;
    let scene = world_scene.as_ref();
    let gfx = Some(&scene_state.host_gfx_scene);

    let sun_unmatched = sun_shadow_unmatched_lights;
    let spot_lights = spot_shadow_map_lights;
    let published = render_frame_products;
    let (_, static_colour, static_emissive, static_distortion, world_run_surfs) = retained.draws();
    let sort_key_distortion = scene
        .and_then(|scene| scene.cull.as_ref())
        .and_then(|cull| cull.sort_key_distortion);
    let map_types = lights.types.as_slice();
    let light_types_owned = super::dlight_receivers::combined_light_types(map_types, inputs);
    let sun_receivers = super::SunShadowReceivers {
        present: sun_shadow_map_present,
        unmatched: *sun_unmatched,
    };
    let light_types = map_types;
    let stamp = CameraFillStamp {
        static_membership: retained.membership_revision,
        xmodel_membership: xmodel_lane.membership_revision,
        fx_membership: fx_lane.membership_revision,
        xmodel_payload: xmodel_lane.payload_revision,
        fx_payload: fx_lane.payload_revision,
        catalog: inputs.catalog_generation.get(),
        colour_tech: draw_method.tech_type().0,
        emissive_tech: draw_method.emissive_tech_type().0,
        dfog: inputs.dfog,
        sun_present: sun_receivers,
        distortion_enabled: distortion_settings.enabled,
        distortion_sort_key: sort_key_distortion,
        light_types_id: light_types_id(light_types),
        spot_lights_id: light_types_id(&spot_lights.0),
    };
    let composition_digest = stamp.digest();
    let CameraProducts {
        colour,
        emissive,
        distortion,
        light,
        colour_persist,
        emissive_persist,
        light_persist,
        last_fill,
    } = camera_products;
    let payload_hold =
        last_fill.is_some_and(|prev| prev.composition_eq(stamp) && prev.payload_eq(stamp));
    if payload_hold
        && colour_persist.restore_compacted(colour, published.product(FrameProductKind::Colour))
        && emissive_persist
            .restore_compacted(emissive, published.product(FrameProductKind::Emissive))
    {
        colour.generation_id = retained.generation_id;
        colour.list_digest = composition_digest;
        colour.status = FrameProductStatus::Ready {
            tech_type: draw_method.tech_type(),
            target: ProductTarget::Core3dViewColour,
        };
        emissive.generation_id = retained.generation_id;
        emissive.list_digest = composition_digest;
        emissive.status = FrameProductStatus::Ready {
            tech_type: draw_method.emissive_tech_type(),
            target: ProductTarget::Core3dViewColour,
        };
        distortion.generation_id = inputs.catalog_generation;
        distortion.ordered_draws.clone_from(
            &published
                .product(FrameProductKind::Distortion)
                .ordered_draws,
        );
        distortion.status = published.product(FrameProductKind::Distortion).status;
        ProductListWriter {
            product: light,
            persist: light_persist,
            catalog: &generation.catalog,
            prepared: &generation.prepared,
        }
        .fill_dlight(
            colour,
            inputs,
            scene,
            gfx.map(|g| &g.scene),
            world_run_surfs,
            ProductTechniquePolicy {
                base: draw_method.tech_type(),
                light_types: light_types_owned.as_slice(),
                dfog: inputs.dfog,
                remap_lit: true,
                sun_shadow_map: super::SunShadowReceivers::NONE,
                spot_shadowed: &spot_lights.0,
            },
        );
        *last_fill = Some(stamp);
        return;
    }

    colour.begin_fill(COLOUR_MISSING);
    emissive.begin_fill(COLOUR_MISSING);
    distortion.begin_fill(COLOUR_MISSING);
    colour_persist.prepare(inputs.catalog_generation);
    emissive_persist.prepare(inputs.catalog_generation);

    let reuse_compact = last_fill.is_some_and(|prev| prev.composition_eq(stamp));
    let overlay_pair = {
        let colour_keep = |draw: &RetainedDrawItem| {
            distortion_settings.enabled
                || ProductTechniquePolicy {
                    base: draw_method.tech_type(),
                    remap_lit: true,
                    light_types,
                    dfog: inputs.dfog,
                    sun_shadow_map: sun_receivers,
                    spot_shadowed: &spot_lights.0,
                }
                .keep_colour(draw, &generation.catalog)
        };
        let emissive_keep = |draw: &RetainedDrawItem| {
            distortion_settings.enabled
                || ProductTechniquePolicy {
                    base: draw_method.emissive_tech_type(),
                    remap_lit: false,
                    light_types,
                    dfog: inputs.dfog,
                    sun_shadow_map: super::SunShadowReceivers::NONE,
                    spot_shadowed: &[],
                }
                .keep_colour(draw, &generation.catalog)
        };
        let overlay_colour = reuse_compact
            && colour_persist.compacted
            && colour_persist
                .restore_compacted(colour, published.product(FrameProductKind::Colour))
            && overlay_compact_from_lanes(
                &mut colour.ordered_draws,
                &colour_persist.compact_remap,
                [static_colour, &xmodel_lane.colour, &fx_lane.colour],
                colour_keep,
            );
        let overlay_emissive = reuse_compact
            && emissive_persist.compacted
            && emissive_persist
                .restore_compacted(emissive, published.product(FrameProductKind::Emissive))
            && overlay_compact_from_lanes(
                &mut emissive.ordered_draws,
                &emissive_persist.compact_remap,
                [static_emissive, &xmodel_lane.emissive, &fx_lane.emissive],
                emissive_keep,
            );
        overlay_colour && overlay_emissive
    };
    if overlay_pair {
        commit_compacted_payload(
            colour,
            colour_persist,
            retained.generation_id,
            composition_digest,
            draw_method.tech_type(),
            ProductTarget::Core3dViewColour,
        );
        commit_compacted_payload(
            emissive,
            emissive_persist,
            retained.generation_id,
            composition_digest,
            draw_method.emissive_tech_type(),
            ProductTarget::Core3dViewColour,
        );
    } else {
        merge_draw_lanes(
            &mut colour.ordered_draws,
            [static_colour, &xmodel_lane.colour, &fx_lane.colour],
        );
        merge_draw_lanes(
            &mut emissive.ordered_draws,
            [static_emissive, &xmodel_lane.emissive, &fx_lane.emissive],
        );

        if !distortion_settings.enabled {
            for (product, base, remap) in [
                (&mut *colour, draw_method.tech_type(), true),
                (&mut *emissive, draw_method.emissive_tech_type(), false),
            ] {
                product.ordered_draws.retain(|draw| {
                    ProductTechniquePolicy {
                        base,
                        remap_lit: remap,
                        light_types,
                        dfog: inputs.dfog,
                        sun_shadow_map: if remap {
                            sun_receivers
                        } else {
                            super::SunShadowReceivers::NONE
                        },
                        spot_shadowed: if remap { spot_lights.0.as_slice() } else { &[] },
                    }
                    .keep_colour(draw, &generation.catalog)
                });
            }
        }
        ProductListWriter {
            product: colour,
            persist: colour_persist,
            catalog: &generation.catalog,
            prepared: &generation.prepared,
        }
        .apply_camera(
            retained.generation_id,
            ProductTechniquePolicy {
                base: draw_method.tech_type(),
                light_types,
                dfog: inputs.dfog,
                remap_lit: true,
                sun_shadow_map: sun_receivers,
                spot_shadowed: &spot_lights.0,
            },
            ProductTarget::Core3dViewColour,
            composition_digest,
            reuse_compact,
        );
        ProductListWriter {
            product: emissive,
            persist: emissive_persist,
            catalog: &generation.catalog,
            prepared: &generation.prepared,
        }
        .apply_camera(
            retained.generation_id,
            ProductTechniquePolicy {
                base: draw_method.emissive_tech_type(),
                light_types,
                dfog: inputs.dfog,
                remap_lit: false,
                sun_shadow_map: super::SunShadowReceivers::NONE,
                spot_shadowed: &[],
            },
            ProductTarget::Core3dViewColour,
            composition_digest,
            reuse_compact,
        );
    }

    distortion.generation_id = inputs.catalog_generation;
    match sort_key_distortion {
        Some(sort_key) if distortion_settings.enabled => {
            let lanes = [
                static_distortion,
                &xmodel_lane.distortion,
                &fx_lane.distortion,
            ];
            distortion.ordered_draws.clone_from(
                &published
                    .product(FrameProductKind::Distortion)
                    .ordered_draws,
            );
            if !reuse_compact
                || !overlay_filter_from_lanes(&mut distortion.ordered_draws, lanes, |draw| {
                    distortion_sort_keep(draw, sort_key)
                })
            {
                merge_draw_lanes(&mut distortion.ordered_draws, lanes);
                distortion
                    .ordered_draws
                    .retain(|draw| distortion_sort_keep(draw, sort_key));
            }
            distortion.status = FrameProductStatus::ResolveReady {
                target: ProductTarget::ResolvedPostSun,
            };
        }
        Some(_) => {
            distortion.status = FrameProductStatus::ResolveReady {
                target: ProductTarget::ResolvedPostSun,
            };
        }
        None => {
            distortion.status =
                FrameProductStatus::Missing(MissingProductCause::MissingDistortionSortKey);
        }
    }
    ProductListWriter {
        product: light,
        persist: light_persist,
        catalog: &generation.catalog,
        prepared: &generation.prepared,
    }
    .fill_dlight(
        colour,
        inputs,
        scene,
        gfx.map(|g| &g.scene),
        world_run_surfs,
        ProductTechniquePolicy {
            base: draw_method.tech_type(),
            light_types: light_types_owned.as_slice(),
            dfog: inputs.dfog,
            remap_lit: true,
            sun_shadow_map: super::SunShadowReceivers::NONE,
            spot_shadowed: &spot_lights.0,
        },
    );
    *last_fill = Some(stamp);
}

fn dlight_list_digest(composition_digest: u64, inputs: &FrameAssemblyInputs) -> u64 {
    let mut digest = composition_digest;
    for (i, light) in inputs
        .primary_lights
        .iter()
        .enumerate()
        .skip(inputs.map_light_n)
    {
        digest ^= u64::from(i as u32).rotate_left(8)
            ^ u64::from(light.origin[0].to_bits())
            ^ u64::from(light.origin[1].to_bits()).rotate_left(11)
            ^ u64::from(light.origin[2].to_bits()).rotate_left(22)
            ^ u64::from(light.radius.to_bits()).rotate_left(3)
            ^ u64::from(light.light_type);
    }
    digest
}

pub fn publish_frame_products(
    anim: &render_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
    scene_state: &render_scene::RenderSceneState,
) {
    let inputs = &frontend.frame_assembly_inputs;
    let material_frame = &frontend.material_frame_inputs;
    let retained = &frontend.static_draw_lane;
    let focus = &anim.render_focus;
    let prepared = Some(&scene_state.prepared_scene_view);
    let frame = &mut frontend.render_frame_products;
    let camera = &mut frontend.camera_products;
    let sun = &mut frontend.sun_product;
    let spot = &mut frontend.spot_product;
    let (_, _, _, _, world_run_surfs) = retained.draws();
    frame.frame_id = inputs.frame_id;
    frame.camera_world = material_frame.portal.as_ref().map_or(0, |p| p.camera_world);
    frame.view_origin = material_frame.view_origin;
    frame.begin_fill();
    frame.set_world_run_surfs(world_run_surfs);
    frame.adopt(&mut camera.colour);
    frame.adopt(&mut camera.light);
    frame.adopt(&mut camera.emissive);
    frame.adopt(&mut camera.distortion);
    frame.adopt(&mut sun.product);
    frame.adopt(&mut spot.product);
    let focused = focus.frame.clone();
    frame.set_focus(focused.clone());
    frame.finish_fill();
    if let Some(focused) = focused.as_ref() {
        let camera_origin = prepared.map(|view| view.eye.to_array());
        perf::instant!("render_owner_plan", "iw4l.render", |ctx| {
            let (
                frame_id,
                owner_kind,
                owner_id,
                model,
                outcome,
                object_id,
                camera_hidden,
                lighting_handle,
                planned_surfaces,
            ): FrameProductFields<'_> = (
                frame.frame_id,
                "script_model",
                focused.owner_id,
                focused.model.as_deref(),
                focused.outcome,
                focused.object_id,
                focused.camera_hidden,
                focused.lighting_handle,
                focused.planned_surfaces,
            );
            ctx.arg("frame_id", frame_id as i64);
            ctx.arg("owner_kind", owner_kind);
            ctx.arg("owner_id", i64::from(owner_id));
            ctx.arg("model", model);
            ctx.arg("outcome", outcome);
            ctx.arg("object_id", object_id.map(i64::from));
            if let Some(origin) = camera_origin {
                ctx.arg("camera_x", f64::from(origin[0]));
                ctx.arg("camera_y", f64::from(origin[1]));
                ctx.arg("camera_z", f64::from(origin[2]));
            }
            if let Some(hidden) = camera_hidden {
                ctx.arg("camera_hidden", i64::from(u8::from(hidden)));
            }
            ctx.arg("lighting_handle", lighting_handle.map(i64::from));
            ctx.arg("planned_surfaces", i64::from(planned_surfaces));
        });
    }

    let draws = frame
        .product(FrameProductKind::Colour)
        .ordered_draws
        .len()
        .saturating_add(frame.product(FrameProductKind::Light).ordered_draws.len())
        .saturating_add(
            frame
                .product(FrameProductKind::Emissive)
                .ordered_draws
                .len(),
        )
        .saturating_add(
            frame
                .product(FrameProductKind::SunShadow)
                .ordered_draws
                .len(),
        )
        .saturating_add(
            frame
                .product(FrameProductKind::SpotShadow)
                .ordered_draws
                .len(),
        );
    perf::counter!("draws", "iw4l.render", draws as f64);
}

/// The camera's receiver policy needs the baked sun-presence flag, but
/// does not depend on the sun product itself.
pub fn execute_frame_products(
    frontend: &mut crate::RenderFrontendState,
    scene_state: &render_scene::RenderSceneState,
) {
    let (sun_ready, camera_sun) = std::sync::mpsc::sync_channel(1);
    frame::workers::compute_pool().in_place_scope(|scope| {
        let frame_assembly_inputs = &frontend.frame_assembly_inputs;
        let material_generation = &frontend.material_generation;
        let material_frame_inputs_sun_shadow = &frontend.material_frame_inputs.sun_shadow;
        let material_frame_inputs_portal = &frontend.material_frame_inputs.portal;
        let xmodel_draw_plan = &frontend.xmodel_draw_plan;
        let static_sun_casters = &mut frontend.static_sun_casters;
        let sun_shadow_caster_plan = &mut frontend.sun_shadow_caster_plan;
        let sun_shadow_map_present = &mut frontend.sun_shadow_map_present;
        let static_draw_lane = &frontend.static_draw_lane;
        let map_primary_light_types = &frontend.map_primary_light_types;
        let world_draw_gpu_plan = &frontend.world_draw_gpu_plan;
        let smodel_gpu_plan = &frontend.smodel_gpu_plan;
        let sun_product = &mut frontend.sun_product;
        let sun_ready = sun_ready;
        scope.spawn(move |_| {
            let _s = perf::span!("assemble_sun_shadow", "iw4l.render");
            bake_sun_shadow_casters(
                frame_assembly_inputs,
                material_generation,
                material_frame_inputs_sun_shadow,
                material_frame_inputs_portal,
                xmodel_draw_plan,
                static_sun_casters,
                sun_shadow_caster_plan,
                sun_shadow_map_present,
            );
            // Publish only the receiver flag; the sun product stays exclusively
            // borrowed by this task until the scope joins.
            sun_ready
                .send(sun_shadow_map_present.0)
                .expect("camera receiver");
            execute_sun_product(
                frame_assembly_inputs,
                material_generation,
                material_frame_inputs_sun_shadow,
                static_draw_lane,
                map_primary_light_types,
                world_draw_gpu_plan,
                xmodel_draw_plan,
                smodel_gpu_plan,
                &*sun_shadow_map_present,
                sun_shadow_caster_plan,
                sun_product,
            );
        });
        {
            let _s = perf::span!("assemble_spot_shadow", "iw4l.render");
            bake_spot_shadow_casters(
                &frontend.frame_assembly_inputs,
                &frontend.material_generation,
                &frontend.static_draw_lane,
                &frontend.world_draw_gpu_plan,
                &frontend.xmodel_draw_plan,
                &frontend.smodel_gpu_plan,
                &frontend.lod_ramp_dvar,
                &mut frontend.spot_shadow_caster_plan,
                &mut frontend.spot_shadow_map_lights,
                &frontend.material_frame_inputs.portal,
                &mut frontend.material_frame_inputs.spot_receivers,
                &frontend.world_scene,
                scene_state,
            );
        }
        scope.spawn(|_| {
            let _s = perf::span!("assemble_spot_shadow", "iw4l.render");
            execute_spot_product(
                &frontend.frame_assembly_inputs,
                &frontend.material_generation,
                &frontend.static_draw_lane,
                &frontend.map_primary_light_types,
                &mut frontend.spot_shadow_caster_plan,
                &mut frontend.spot_product,
            );
        });
        let sun_present = camera_sun.recv().expect("sun caster bake");
        execute_camera_products(
            &frontend.frame_assembly_inputs,
            &frontend.static_draw_lane,
            &frontend.xmodel_draw_lane,
            &frontend.fx_draw_lane,
            &frontend.colour_draw_method,
            &frontend.distortion_settings,
            &frontend.material_generation,
            &frontend.map_primary_light_types,
            &frontend.world_scene,
            sun_present,
            &frontend.sun_shadow_unmatched_lights,
            &frontend.spot_shadow_map_lights,
            &frontend.render_frame_products,
            &mut frontend.camera_products,
            scene_state,
        );
    });
}
