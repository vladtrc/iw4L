use super::lit_draw_method::{MapPrimaryLightTypes, SunShadowMapPresent, SunShadowUnmatchedLights};
use super::retained_list::{FxDrawLane, StaticDrawLane, SunShadowCasterPlan, XModelDrawLane};
use super::spot_shadow_casters::SpotShadowCasterPlan;
use super::tess::{smodel::SmodelGpuPlan, world::WorldDrawGpuPlan, xmodel::XModelDrawPlan};
use crate::prepare::scene::{lod_settings::LodRampDvar, world::WorldScene};
use frame::collections::HashMap;
use glam::prelude::*;
use std::sync::Arc;

use super::command_context::LightAttenuationBind;

use super::TechType;
use super::material_runtime::{
    MaterialGenerationId, MaterialRefusal, PreparedMaterialTable, RuntimeCodeSources,
    RuntimeMaterialCatalog, RuntimeProgramRegistry, SurfaceSamplerInputs,
};
use super::retained_list::{RetainedDrawItem, RetainedDrawKind};
pub use render_gpu::contracts::{
    FrameProduct, FrameProductKind, FrameProductStatus, FrameProductsSnapshot, MissingProductCause,
    ProductTarget, SpotShadowFrameSlot,
};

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
        if Arc::strong_count(&self.banks[self.write]) > 1 {
            self.banks[self.write] = Arc::new(FrameProductsSnapshot::empty());
        }
        let snap = Arc::get_mut(&mut self.banks[self.write]).expect("write bank is unique");
        snap.frame_id = 0;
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
    pub gpu_materials: Arc<asset_material::GpuMaterialTable>,
    pub programs: RuntimeProgramRegistry,
    /// Shader decode refusals from this generation, consumed by the visual golden gate.
    pub shader_decode_errors: Option<u32>,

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

    pub spot_receivers: Vec<Option<render_gpu::contracts::SpotShadowReceiver>>,

    pub portal: Option<render_gpu::contracts::PortalView>,
    pub world_cameras: Vec<Option<render_gpu::contracts::WorldCamera>>,
    pub world_fog_colors: Vec<[f32; 4]>,
}

pub(crate) fn admit_material_generation(
    catalog: Arc<RuntimeMaterialCatalog>,
    gpu_materials: Arc<asset_material::GpuMaterialTable>,
    programs: RuntimeProgramRegistry,
    prepared: Arc<PreparedMaterialTable>,
    profile: asset_core::RuntimeProfile,
    shader_decode_errors: u32,
) -> MaterialGeneration {
    let postfx = super::build_runtime_postfx(&catalog, &prepared, &programs);
    let blood = super::build_runtime_blood(&catalog, &prepared, &programs, profile)
        .inspect_err(|cause| diag::warn!(World, "blood material admission: RED cause={cause:?}"))
        .ok();
    MaterialGeneration {
        catalog,
        gpu_materials,
        prepared,
        programs,
        shader_decode_errors: Some(shader_decode_errors),
        postfx,
        blood,
    }
}

/// Only the input-to-admitted row map persists beside the published product.
/// Technique/refusal/geometry metadata belongs to the published snapshot.
#[derive(Debug, Default)]
struct ProductCompaction {
    compact_seen: HashMap<LogicalInputKey, u32>,
    compact_remap: Vec<u32>,
}

fn compact_product_matches(
    previous: &FrameProduct,
    generation: MaterialGenerationId,
    digest: u64,
    tech_type: TechType,
    target: ProductTarget,
) -> bool {
    previous.generation_id == generation
        && previous.list_digest == digest
        && previous.status == (FrameProductStatus::Ready { tech_type, target })
        && previous.ordered_draws.len() == previous.draw_tech.len()
}

fn restore_compact_metadata(product: &mut FrameProduct, previous: &FrameProduct) {
    product.camera_static.clone_from(&previous.camera_static);
    product.draw_tech.clone_from(&previous.draw_tech);
    product.code_sampler_mask = previous.code_sampler_mask;
    product
        .material_refusals
        .clone_from(&previous.material_refusals);
    product.has_codemesh = previous.has_codemesh;
    product.world_geometry_id = previous.world_geometry_id;
    product.sun_near_n = previous.sun_near_n;
    product.generation_id = previous.generation_id;
    product.list_digest = previous.list_digest;
    product.status = previous.status;
}

impl ProductCompaction {
    fn reuse_payload(
        &self,
        product: &mut FrameProduct,
        previous: &FrameProduct,
        generation: MaterialGenerationId,
        digest: u64,
        tech_type: TechType,
        target: ProductTarget,
    ) -> bool {
        if !compact_product_matches(previous, generation, digest, tech_type, target)
            || self.compact_remap.len() != product.ordered_draws.len()
        {
            return false;
        }
        // Validate the entire retained mapping before overwriting any input.
        // A refused reuse must leave the uncompacted inputs intact.
        let mut n = 0;
        for &slot in &self.compact_remap {
            if slot as usize == n {
                n += 1;
            }
        }
        if n != previous.draw_tech.len() {
            return false;
        }
        if n != product.ordered_draws.len() {
            let mut filled = 0;
            for (input, &slot) in self.compact_remap.iter().enumerate() {
                if slot as usize == filled {
                    if filled != input {
                        product.ordered_draws[filled] = product.ordered_draws[input];
                    }
                    filled += 1;
                }
            }
            product.ordered_draws.truncate(filled);
        }
        restore_compact_metadata(product, previous);
        true
    }
}

fn content_digest(words: impl IntoIterator<Item = u64>) -> u64 {
    let mut id = super::list::CONTENT_ID_SEED;
    for word in words {
        super::list::mix_content_id(&mut id, word);
    }
    id
}

fn light_types_id(types: &[u8]) -> u64 {
    let mut id = super::list::CONTENT_ID_SEED;
    super::list::mix_content_bytes(&mut id, types);
    id
}

// The published world_run_revision independently identifies the run member table.
fn world_geometry_id(product: &FrameProduct) -> u64 {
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
    material_id: Option<asset_material::runtime::MaterialAssetId>,
    material_rank: u32,
    packed: u64,
    tech: u8,
    kind_tag: u8,
    lod: u8,
    lod_surfaces: Option<[u32; 4]>,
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
        lod: match draw.kind {
            RetainedDrawKind::Smodel { lod, .. } => lod,
            _ => 0,
        },
        lod_surfaces: match draw.kind {
            RetainedDrawKind::Smodel { lod_surfaces, .. } => lod_surfaces,
            _ => None,
        },
        a,
        b,
    }
}

#[derive(Clone, Copy)]
struct ProductTechniquePolicy<'a> {
    base: TechType,
    light_types: &'a [u8],
    dfog: bool,
    remap_lit: bool,
    sun_shadow_map: super::SunShadowReceivers,
}

// Spot shadow capability is a material property, not a frame's RT assignment.
fn resolve_spot_technique<T>(
    tech: TechType,
    mut resolve: impl FnMut(TechType) -> Result<T, MaterialRefusal>,
) -> (TechType, Result<T, MaterialRefusal>) {
    let result = resolve(tech);
    if matches!(
        &result,
        Err(MaterialRefusal::TechniqueAbsent { .. } | MaterialRefusal::EmptyTechnique { .. })
    ) {
        let fallback = match tech.0 {
            0x11 | 0x12 | 0x1f | 0x20 => TechType(tech.0 - 2),
            lighting_iw4::TECHNIQUE_LIGHT_SPOT_SHADOW => {
                TechType(lighting_iw4::TECHNIQUE_LIGHT_SPOT)
            }
            _ => return (tech, result),
        };
        return (fallback, resolve(fallback));
    }
    (tech, result)
}

impl ProductTechniquePolicy<'_> {
    fn keep_colour(self, draw: &RetainedDrawItem, catalog: &RuntimeMaterialCatalog) -> bool {
        let Self {
            base,
            remap_lit,
            light_types,
            dfog,
            sun_shadow_map,
        } = self;
        let tech = if remap_lit {
            super::colour_lit_technique(base, draw.key, light_types, dfog, sun_shadow_map)
        } else {
            base
        };
        let key = asset_material::runtime::MaterialDrawKey::new(draw.key, draw.material_rank)
            .with_material_id(draw.material_id);
        let (_, result) = resolve_spot_technique(tech, |tech| {
            super::material_runtime::resolve_material_technique(catalog, key, tech)
        });
        !result.is_ok_and(|(_, technique)| technique.flags & 1 != 0)
    }
}

struct ProductListWriter<'a> {
    product: &'a mut FrameProduct,
    persist: &'a mut ProductCompaction,
    catalog: &'a RuntimeMaterialCatalog,
    prepared: &'a PreparedMaterialTable,
}

impl ProductListWriter<'_> {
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
                TechType(lighting_iw4::additional_light_tech_type(light_type, true))
            } else if remap_lit
                && tech_type.0 == lighting_iw4::GFX_DRAW_METHOD_LIT_BEGIN
                && asset_material::runtime::resolve_sorted_material(
                    catalog,
                    asset_material::runtime::MaterialDrawKey::new(draw.key, draw.material_rank)
                        .with_material_id(draw.material_id),
                )
                .is_ok_and(|material| material.draw_rules.unlit_sky)
            {
                TechType(asset_iw4::TECHNIQUE_UNLIT as u8 + u8::from(dfog))
            } else if remap_lit {
                super::colour_lit_technique(tech_type, draw.key, light_types, dfog, sun_shadow_map)
            } else {
                tech_type
            };
            let material_key =
                asset_material::runtime::MaterialDrawKey::new(draw.key, draw.material_rank)
                    .with_material_id(draw.material_id);
            // The requested technique is stable for the logical input; dedup
            // before material lookup, even if the material needs the fallback.
            let key = logical_input_key(&draw, draw_tech);
            if let Some(&compact) = persist.compact_seen.get(&key) {
                persist.compact_remap.push(compact);
                continue;
            }
            let (draw_tech, mask) = resolve_spot_technique(draw_tech, |tech| {
                super::draw_code_sampler_mask(catalog, prepared, material_key, tech)
            });
            let mask = match mask {
                Ok(mask) => mask,
                Err(cause) => {
                    product
                        .material_refusals
                        .push(render_gpu::contracts::FrameMaterialRefusal {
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
        self.product.world_geometry_id = world_geometry_id(self.product);
        self.product.status = FrameProductStatus::Ready { tech_type, target };
    }
    fn fill_dlight(
        &mut self,
        colour: &FrameProduct,
        inputs: &FrameAssemblyInputs,
        scene: Option<&crate::prepare::scene::world::WorldScene>,
        gfx: Option<&crate::scene::GfxScene>,
        world_run_surfs: &[u16],
        policy: ProductTechniquePolicy<'_>,
    ) {
        let light = &mut *self.product;

        light.begin_fill(COLOUR_MISSING);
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
            for draw in colour.camera_items() {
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
        self.fill(
            colour.generation_id,
            policy,
            ProductTarget::Core3dViewColour,
            dlight_list_digest(colour.list_digest, inputs),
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

fn merge_draw_lanes<'a>(
    out: &mut Vec<RetainedDrawItem>,
    static_rows: impl ExactSizeIterator<Item = &'a RetainedDrawItem>,
    xmodel: &'a [RetainedDrawItem],
    fx: &'a [RetainedDrawItem],
) {
    out.clear();
    out.reserve(static_rows.len() + xmodel.len() + fx.len());
    let mut static_rows = static_rows.peekable();
    let mut xmodel = xmodel.iter().peekable();
    let mut fx = fx.iter().peekable();
    while let Some(next) = next_merge_lane([
        static_rows.peek().copied(),
        xmodel.peek().copied(),
        fx.peek().copied(),
    ]) {
        let item = match next {
            0 => static_rows.next(),
            1 => xmodel.next(),
            _ => fx.next(),
        };
        out.push(*item.expect("selected merge lane is nonempty"));
    }
}

fn next_merge_lane(lanes: [Option<&RetainedDrawItem>; 3]) -> Option<usize> {
    let mut next: Option<(usize, (u64, u32))> = None;
    for (lane_index, item) in lanes.into_iter().enumerate() {
        let Some(item) = item else { continue };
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

fn distortion_sort_keep(draw: &RetainedDrawItem, sort_key: u32) -> bool {
    u32::from(dpvs_iw4::unpack(dpvs_iw4::GfxDrawSurf { packed: draw.key }).primary_sort_key)
        == sort_key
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
    pub local_light_bindings: Vec<asset_material::runtime::CompiledConstantOverlay>,
    pub reflection_probe_sh: Vec<Option<[[f32; 4]; 3]>>,
    pub smodel_lighting_sh: std::sync::Arc<Vec<Option<[[f32; 4]; 3]>>>,
    pub xmodel_lighting_base: u32,
    pub xmodel_lighting_sh: std::sync::Arc<Vec<Option<[[f32; 4]; 3]>>>,
}

pub fn open_frame_products(
    fx: &crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    scene_state: &crate::scene::RenderSceneState,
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
    let mat_frame = &mut frontend.material_frame_inputs;
    spot_casters.clear_frame();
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
    colour_persist: ProductCompaction,
    emissive_persist: ProductCompaction,
    light_persist: ProductCompaction,
    resident_colour: Option<Arc<FrameProduct>>,
    resident_emissive: Option<Arc<FrameProduct>>,
}

impl Default for CameraProducts {
    fn default() -> Self {
        Self {
            colour: FrameProduct::missing(FrameProductKind::Colour),
            emissive: FrameProduct::missing(FrameProductKind::Emissive),
            distortion: FrameProduct::missing(FrameProductKind::Distortion),
            light: FrameProduct::missing(FrameProductKind::Light),
            colour_persist: ProductCompaction::default(),
            emissive_persist: ProductCompaction::default(),
            light_persist: ProductCompaction::default(),
            resident_colour: None,
            resident_emissive: None,
        }
    }
}

#[derive(Debug)]
pub struct SunProduct {
    product: FrameProduct,
    persist: ProductCompaction,
    dynamic_persist: ProductCompaction,
    shared_source: Option<Arc<Vec<RetainedDrawItem>>>,
    shared_product: Option<Arc<FrameProduct>>,
}

impl Default for SunProduct {
    fn default() -> Self {
        Self {
            product: FrameProduct::missing(FrameProductKind::SunShadow),
            persist: ProductCompaction::default(),
            dynamic_persist: ProductCompaction::default(),
            shared_source: None,
            shared_product: None,
        }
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

#[derive(Debug)]
pub struct SpotProduct {
    product: FrameProduct,
    persist: ProductCompaction,
}

impl Default for SpotProduct {
    fn default() -> Self {
        Self {
            product: FrameProduct::missing(FrameProductKind::SpotShadow),
            persist: ProductCompaction::default(),
        }
    }
}

struct ResidentSunBsp {
    world: usize,
    sun_light: Option<u8>,
    rows: SunShadowCasterPlan,
    smodel_vis: Vec<u8>,
}

struct ResidentSunRows {
    world: u64,
    catalog: MaterialGenerationId,
    smodels: super::retained_list::ResidentSunSmodels,
    bsp_scratch: Vec<u16>,
    bsp: Option<ResidentSunBsp>,
    root_selection: super::retained_list::RootSunSelection,
}

#[derive(Default)]
pub(crate) struct StaticSunCasters {
    partitions: Option<[super::SunShadowCasterPlan; 2]>,
    root_items: Option<Arc<Vec<RetainedDrawItem>>>,
    sun_lod: Option<render_gpu::contracts::ModelLodFrame>,
    resident: Option<ResidentSunRows>,
}

pub(crate) fn bake_static_sun_shadow_casters_into(
    frontend: &crate::RenderFrontendState,
    staged: &mut StaticSunCasters,
) {
    let _static = perf::span!("static_sun", "iw4l.render");
    let generation = &frontend.material_generation;
    let frame = &frontend.material_frame_inputs;
    let scene = frontend.world_scene.as_ref();
    let world_plan = frontend.world_draw_gpu_plan.as_ref();
    let smodel_plan = frontend.smodel_gpu_plan.as_ref();
    let lod_ramp = &frontend.lod_ramp_dvar;
    let smodel_lighting = frontend.world_smodel_lighting.as_ref();
    let camera_view = frame.view_from_world;
    staged.partitions = None;
    staged.root_items = None;
    staged.sun_lod = None;
    let (Some(_), Some(scene), Some(world_plan), Some(smodel_plan)) =
        (frame.sun_shadow, scene, world_plan, smodel_plan)
    else {
        return;
    };
    if let Some(cull) = scene.cull.as_ref() {
        let surf_n = cull.surface_materials.len();
        let smodel_n = cull.smodel_vis.len().max(cull.static_model_bounds.len());
        let lod_origin_eye = camera_view.map(|view| view.inverse().transform_point3(Vec3::ZERO));
        let (dpvs, surface_base, surface_count, smodel_base, smodel_count) =
            if cull.cell_vis_world == 0 {
                (&cull.dpvs, 0, surf_n, 0, smodel_n)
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
                    layer.dpvs.smodel_bounds.len(),
                )
            };
        let catalog = &generation.catalog;
        let catalog_id = catalog.generation_id();
        if staged
            .resident
            .as_ref()
            .is_none_or(|rows| rows.world != scene.products_id || rows.catalog != catalog_id)
        {
            staged.resident = Some(ResidentSunRows {
                world: scene.products_id,
                catalog: catalog_id,
                smodels: super::retained_list::ResidentSunSmodels::new(
                    smodel_plan,
                    catalog,
                    smodel_lighting,
                ),
                bsp_scratch: Vec::new(),
                bsp: None,
                root_selection: Default::default(),
            });
        }
        let resident = staged.resident.as_mut().expect("resident sun rows");
        // The sun product belongs to the camera world. Atlas transitions replace
        // that domain instead of mixing foreign casters into the same shadow map.
        if resident.bsp.as_ref().is_none_or(|bsp| {
            bsp.world != cull.cell_vis_world || bsp.sun_light != scene.active_sun_light
        }) {
            // Conservative union of caster cells for the entire admitted map.
            // Retain one immutable static domain for both cascades, independent
            // of camera cell changes; the unified GPU pass clips each cascade.
            let mut broad = vec![0; surf_n];
            let mut broad_smodels = vec![0; smodel_n];
            crate::prepare::scene::cull::admit_all_static_surfaces(
                dpvs,
                &mut broad[surface_base..surface_base + surface_count],
            );
            let model_range = smodel_base..smodel_base + smodel_count;
            if let Some(held) = cull
                .gpu_static_candidates
                .as_ref()
                .map(|held| held.model_vis.as_ref())
                .filter(|held| held.len() == smodel_n)
            {
                broad_smodels[model_range.clone()].copy_from_slice(&held[model_range]);
            } else {
                crate::prepare::scene::cull::admit_retained_static_smodels(
                    &cull.static_model_present[model_range.clone()],
                    &mut broad_smodels[model_range],
                );
            }
            let rows = super::retained_list::bake_resident_sun_bsp(
                &broad,
                cull,
                world_plan,
                catalog,
                &mut resident.bsp_scratch,
            );
            resident.root_selection.invalidate();
            resident.bsp = Some(ResidentSunBsp {
                world: cull.cell_vis_world,
                sun_light: scene.active_sun_light,
                rows,
                smodel_vis: broad_smodels,
            });
        }
        let resident_bsp = resident
            .bsp
            .as_ref()
            .expect("camera-world resident sun rows");
        let broad_smodels = resident_bsp.smodel_vis.as_slice();
        let ramp = lod_ramp.args();
        staged.sun_lod = frontend
            .model_lod_publication
            .frame(lod_origin_eye.map(|v| v.to_array()), ramp.scale_last);
        let bake = super::retained_list::SunShadowBake {
            cull,
            world_plan,
            smodel_plan,
            catalog,
            smodel_rows: &resident.smodels,
        };

        // The immutable camera-world domain is shared by both cascades; the
        // unified GPU pass owns their visibility. Moving brushes stay dynamic.
        let (near, far) = rayon::join(|| bake.bake_bsp(&[]), || bake.bake_bsp(&[]));
        let mut plans = [near, far];
        staged.root_items = bake.finish(
            &mut plans,
            broad_smodels,
            &mut resident.root_selection,
            &resident_bsp.rows,
        );
        staged.partitions = Some(plans);
    }
}

fn bake_sun_shadow_casters(
    frame_assembly_inputs: &FrameAssemblyInputs,
    material_generation: &MaterialGeneration,
    sun_shadow: &Option<super::SunShadowForcedFrame>,
    portal: &Option<render_gpu::contracts::PortalView>,
    xmodel_draw_plan: &XModelDrawPlan,
    static_sun_casters: &mut StaticSunCasters,
    sun_shadow_caster_plan: &mut SunShadowCasterPlan,
    sun_shadow_map_present: &mut SunShadowMapPresent,
) {
    let inputs = frame_assembly_inputs;
    let generation = material_generation;

    let staged = static_sun_casters;
    let casters = sun_shadow_caster_plan;
    let present = sun_shadow_map_present;
    present.0 = false;
    let Some([mut near, mut far]) = staged.partitions.take() else {
        return;
    };
    if sun_shadow.is_none() {
        return;
    }
    let gen_changed = casters.generation_id != inputs.catalog_generation;
    let dynamic_items = super::retained_list::collect_xmodel_sun_shadow_casters(
        xmodel_draw_plan,
        &generation.catalog,
        portal.as_ref(),
    );
    let mut ordered0 = std::mem::take(&mut near.items);
    let mut ordered1 = std::mem::take(&mut far.items);
    if let Some(portal) = portal.as_ref() {
        ordered0.retain(|item| portal.camera_sun_caster(&item.kind));
        ordered1.retain(|item| portal.camera_sun_caster(&item.kind));
    }
    let sun_near_n = ordered0.len();
    ordered0.extend(ordered1);
    *casters = near;
    casters.dynamic_items = dynamic_items;
    casters.sun_near_n = sun_near_n;
    casters.items = ordered0;
    casters.root_items = staged.root_items.take();
    casters.sun_lod = staged.sun_lod.take();
    let root_n = casters.root_items.as_ref().map_or(0, |rows| rows.len());
    if gen_changed {
        diag::info!(
            World,
            "sun-shadow casters: drawn_items={} near_n={} resident_shared={}",
            casters.items.len() + casters.dynamic_items.len() + 2 * root_n,
            casters.sun_near_n + casters.dynamic_items.len() + root_n,
            root_n
        );
    }

    present.0 = !casters.items.is_empty() || !casters.dynamic_items.is_empty() || root_n != 0;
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
    previous: &FrameProduct,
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
        dynamic_persist,
        shared_source,
        shared_product,
    } = sun_product;
    product.begin_fill(SUN_MISSING);
    if !present.0 {
        return;
    }
    let light_types = lights.types.as_slice();
    let world_run_surfs = retained.world_run_surfs.as_slice();

    let (Some(_), Some(world_plan), Some(smodel_plan)) = (*sun_shadow, world_plan, smodel_plan)
    else {
        return;
    };
    if casters.items.is_empty() && casters.dynamic_items.is_empty() && casters.root_items.is_none()
    {
        return;
    }
    let xmodel_ranges = xmodel_plan.range_rows();
    let world_ranges = world_plan.surface_ranges();
    let world_verts = world_plan.world_vertex_count;
    let smodel_ranges = smodel_plan.surface_ranges();
    let xmodel_topology = xmodel_plan.topology_revision;

    let policy = ProductTechniquePolicy {
        base: TechType(super::SUN_SHADOW_CASTER_TECH),
        light_types,
        dfog: inputs.dfog,
        remap_lit: false,
        sun_shadow_map: super::SunShadowReceivers::NONE,
    };
    if let Some(source) = casters.root_items.take() {
        if shared_source
            .as_ref()
            .is_none_or(|old| !Arc::ptr_eq(old, &source))
            || shared_product
                .as_ref()
                .is_none_or(|old| old.generation_id != retained.generation_id)
        {
            let mut root = FrameProduct::missing(FrameProductKind::SunShadow);
            root.ordered_draws.extend_from_slice(&source);
            root.sun_near_n = root.ordered_draws.len();
            let digest = content_digest([
                caster_membership(&root.ordered_draws, root.sun_near_n),
                inputs.catalog_generation.get(),
                u64::from(world_verts),
            ]);
            ProductListWriter {
                product: &mut root,
                persist: &mut ProductCompaction::default(),
                catalog: &generation.catalog,
                prepared: &generation.prepared,
            }
            .fill(
                retained.generation_id,
                policy,
                ProductTarget::SunShadowFallbackAtlas,
                digest,
            );
            let packed = crate::build_shadow_geometry(
                &root.ordered_draws,
                world_run_surfs,
                world_ranges,
                world_verts,
                smodel_ranges,
                xmodel_ranges,
            );
            root.sun_packed = Some(Arc::new([packed, Default::default()]));
            *shared_source = Some(source);
            *shared_product = Some(Arc::new(root));
        }
        product.sun_static = shared_product.clone();
    }
    if !casters.dynamic_items.is_empty() {
        let mut dynamic = FrameProduct::missing(FrameProductKind::SunShadow);
        dynamic.ordered_draws = std::mem::take(&mut casters.dynamic_items);
        let digest = content_digest([
            caster_membership(&dynamic.ordered_draws, 0),
            inputs.catalog_generation.get(),
            xmodel_topology,
            xmodel_ranges.len() as u64,
        ]);
        if let Some(previous) = previous.sun_dynamic.as_deref()
            && dynamic_persist.reuse_payload(
                &mut dynamic,
                previous,
                retained.generation_id,
                digest,
                TechType(super::SUN_SHADOW_CASTER_TECH),
                ProductTarget::SunShadowFallbackAtlas,
            )
        {
            dynamic.sun_packed.clone_from(&previous.sun_packed);
        }
        if dynamic.sun_packed.is_none() {
            ProductListWriter {
                product: &mut dynamic,
                persist: dynamic_persist,
                catalog: &generation.catalog,
                prepared: &generation.prepared,
            }
            .fill(
                retained.generation_id,
                policy,
                ProductTarget::SunShadowFallbackAtlas,
                digest,
            );
            let packed = crate::build_shadow_geometry(
                &dynamic.ordered_draws,
                world_run_surfs,
                world_ranges,
                world_verts,
                smodel_ranges,
                xmodel_ranges,
            );
            dynamic.sun_packed = Some(Arc::new([packed, Default::default()]));
        }
        product.sun_dynamic = Some(Arc::new(dynamic));
    }
    product.sun_lod = casters.sun_lod.take();
    product.ordered_draws = std::mem::take(&mut casters.items);
    product.sun_near_n = casters.sun_near_n;
    let digest = content_digest([
        caster_membership(&product.ordered_draws, product.sun_near_n),
        inputs.catalog_generation.get(),
        u64::from(world_verts),
        world_ranges.len() as u64,
        smodel_ranges.len() as u64,
        product
            .sun_static
            .as_ref()
            .map_or(0, |root| root.list_digest),
    ]);
    if let Some(packed) = previous.sun_packed.as_ref()
        && persist.reuse_payload(
            product,
            previous,
            retained.generation_id,
            digest,
            TechType(super::SUN_SHADOW_CASTER_TECH),
            ProductTarget::SunShadowFallbackAtlas,
        )
    {
        product.sun_packed = Some(Arc::clone(packed));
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
        policy,
        ProductTarget::SunShadowFallbackAtlas,
        digest,
    );
    {
        let sun = &mut *product;
        let near_n = sun.sun_near_n.min(sun.ordered_draws.len());
        let draws = sun.ordered_draws.as_slice();

        let [packed0, packed1] =
            frame::workers::compute_map(vec![&draws[..near_n], &draws[near_n..]], |draws| {
                crate::build_shadow_geometry(
                    draws,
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
    portal: &Option<render_gpu::contracts::PortalView>,
    spot_receivers: &mut Vec<Option<render_gpu::contracts::SpotShadowReceiver>>,
    world_scene: &Option<WorldScene>,
    scene_state: &crate::scene::RenderSceneState,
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

    let Some(world) = world_scene.as_ref() else {
        spot_casters.clear_frame();
        spot_receivers.clear();
        return;
    };
    let world_run_surfs = retained.world_run_surfs.as_slice();
    super::spot_shadow_casters::fill_spot_shadow_caster_plan(
        spot_casters,
        spot_occ,
        host_gfx.map(|g| &g.scene),
        world,
        prepared,
        xmodel_plan,
        &generation.catalog,
        retained,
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
    *spot_receivers = spot_casters.receivers_by_light_index();
}

fn execute_spot_product(
    frame_assembly_inputs: &FrameAssemblyInputs,
    material_generation: &MaterialGeneration,
    static_draw_lane: &StaticDrawLane,
    map_primary_light_types: &MapPrimaryLightTypes,
    spot_shadow_caster_plan: &mut SpotShadowCasterPlan,
    previous: &FrameProduct,
    spot_product: &mut SpotProduct,
) {
    let inputs = frame_assembly_inputs;
    let generation = material_generation;
    let retained = static_draw_lane;
    let lights = map_primary_light_types;
    let spot_casters = spot_shadow_caster_plan;
    let SpotProduct { product, persist } = spot_product;
    product.begin_fill(SPOT_MISSING);
    let spot_ready = spot_casters.packed.iter().any(|packed| !packed.is_empty());
    if !spot_ready {
        return;
    }
    let light_types = lights.types.as_slice();

    product.ordered_draws = std::mem::take(&mut spot_casters.items);
    let digest = content_digest([
        caster_membership(&product.ordered_draws, 0),
        inputs.catalog_generation.get(),
        spot_casters.packed.len() as u64,
    ]);
    if !persist.reuse_payload(
        product,
        previous,
        retained.generation_id,
        digest,
        TechType(super::SUN_SHADOW_CASTER_TECH),
        ProductTarget::SpotShadowMaps,
    ) {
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
            },
            ProductTarget::SpotShadowMaps,
            digest,
        );
    }
    product.spot_slots =
        spot_casters.take_frame_slots(&persist.compact_remap, &previous.spot_slots);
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
    render_frame_products: &RenderFrameProducts,
    camera_products: &mut CameraProducts,
    scene_state: &crate::scene::RenderSceneState,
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
    let published = render_frame_products;
    let world_run_surfs = retained.world_run_surfs.as_slice();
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
    let static_digest = content_digest(
        [
            retained.membership_revision,
            inputs.catalog_generation.get(),
            u64::from(draw_method.tech_type().0),
            u64::from(draw_method.emissive_tech_type().0),
            u64::from(inputs.dfog),
            u64::from(sun_receivers.present),
        ]
        .into_iter()
        .chain(sun_receivers.unmatched.0)
        .chain([
            u64::from(distortion_settings.enabled),
            sort_key_distortion.map_or(0, |key| u64::from(key) + 1),
            light_types_id(light_types),
        ]),
    );
    let composition_digest = content_digest([
        static_digest,
        xmodel_lane.membership_revision,
        fx_lane.membership_revision,
    ]);
    let CameraProducts {
        colour,
        emissive,
        distortion,
        light,
        colour_persist,
        emissive_persist,
        light_persist,
        resident_colour,
        resident_emissive,
    } = camera_products;
    let previous = &published.banks[published.published];
    let payload = [xmodel_lane.payload_revision, fx_lane.payload_revision];
    let colour_policy = ProductTechniquePolicy {
        base: draw_method.tech_type(),
        light_types,
        dfog: inputs.dfog,
        remap_lit: true,
        sun_shadow_map: sun_receivers,
    };
    let emissive_policy = ProductTechniquePolicy {
        base: draw_method.emissive_tech_type(),
        light_types,
        dfog: inputs.dfog,
        remap_lit: false,
        sun_shadow_map: super::SunShadowReceivers::NONE,
    };
    let target = ProductTarget::Core3dViewColour;
    for (resident, kind, policy) in [
        (
            &mut *resident_colour,
            FrameProductKind::Colour,
            colour_policy,
        ),
        (
            &mut *resident_emissive,
            FrameProductKind::Emissive,
            emissive_policy,
        ),
    ] {
        if resident.as_ref().is_some_and(|root| {
            compact_product_matches(
                root,
                retained.generation_id,
                static_digest,
                policy.base,
                target,
            )
        }) {
            continue;
        }
        let mut root = FrameProduct::missing(kind);
        root.ordered_draws
            .extend(retained.camera_rows(kind).copied());
        if !distortion_settings.enabled {
            root.ordered_draws
                .retain(|draw| policy.keep_colour(draw, &generation.catalog));
        }
        ProductListWriter {
            product: &mut root,
            persist: &mut ProductCompaction::default(),
            catalog: &generation.catalog,
            prepared: &generation.prepared,
        }
        .fill(retained.generation_id, policy, target, static_digest);
        root.camera_material_rows = root
            .ordered_draws
            .iter()
            .zip(&root.draw_tech)
            .map(|(item, &tech)| {
                asset_material::runtime::prepared_material_rows(
                    &generation.catalog,
                    &generation.prepared,
                    asset_material::runtime::MaterialDrawKey::new(item.key, item.material_rank)
                        .with_material_id(item.material_id),
                    tech,
                    item.kind.material_vertex_type(),
                )
            })
            .collect();
        *resident = Some(Arc::new(root));
    }
    if previous.camera_payload_revision == payload
        && compact_product_matches(
            previous.product(FrameProductKind::Colour),
            retained.generation_id,
            composition_digest,
            colour_policy.base,
            target,
        )
        && compact_product_matches(
            previous.product(FrameProductKind::Emissive),
            retained.generation_id,
            composition_digest,
            emissive_policy.base,
            target,
        )
    {
        for product in [&mut *colour, &mut *emissive] {
            let held = previous.product(product.kind());
            product.ordered_draws.clone_from(&held.ordered_draws);
            restore_compact_metadata(product, held);
        }
        let held = previous.product(FrameProductKind::Distortion);
        distortion.generation_id = held.generation_id;
        distortion.ordered_draws.clone_from(&held.ordered_draws);
        distortion.status = held.status;
    } else {
        colour.begin_fill(COLOUR_MISSING);
        emissive.begin_fill(COLOUR_MISSING);
        distortion.begin_fill(COLOUR_MISSING);
        merge_draw_lanes(
            &mut colour.ordered_draws,
            std::iter::empty(),
            &xmodel_lane.colour,
            &fx_lane.colour,
        );
        merge_draw_lanes(
            &mut emissive.ordered_draws,
            std::iter::empty(),
            &xmodel_lane.emissive,
            &fx_lane.emissive,
        );
        if !distortion_settings.enabled {
            colour
                .ordered_draws
                .retain(|draw| colour_policy.keep_colour(draw, &generation.catalog));
            emissive
                .ordered_draws
                .retain(|draw| emissive_policy.keep_colour(draw, &generation.catalog));
        }
        for (product, persist, policy) in [
            (&mut *colour, colour_persist, colour_policy),
            (&mut *emissive, emissive_persist, emissive_policy),
        ] {
            if persist.reuse_payload(
                product,
                previous.product(product.kind()),
                retained.generation_id,
                composition_digest,
                policy.base,
                target,
            ) {
                continue;
            }
            ProductListWriter {
                product,
                persist,
                catalog: &generation.catalog,
                prepared: &generation.prepared,
            }
            .fill(retained.generation_id, policy, target, composition_digest);
        }

        for (product, root) in [
            (&mut *colour, resident_colour.as_ref()),
            (&mut *emissive, resident_emissive.as_ref()),
        ] {
            if product.camera_static.is_none()
                && let Some(root) = root
            {
                product.code_sampler_mask |= root.code_sampler_mask;
                product.has_codemesh |= root.has_codemesh;
                product.world_geometry_id = root.world_geometry_id;
                product
                    .material_refusals
                    .extend_from_slice(&root.material_refusals);
                product.camera_static = Some(Arc::clone(root));
            }
        }

        distortion.generation_id = inputs.catalog_generation;
        match sort_key_distortion {
            Some(sort_key) if distortion_settings.enabled => {
                merge_draw_lanes(
                    &mut distortion.ordered_draws,
                    retained.camera_rows(FrameProductKind::Distortion),
                    &xmodel_lane.distortion,
                    &fx_lane.distortion,
                );
                distortion
                    .ordered_draws
                    .retain(|draw| distortion_sort_keep(draw, sort_key));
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
        },
    );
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
    _anim: &crate::presentation_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
    scene_state: &crate::scene::RenderSceneState,
) {
    let inputs = &frontend.frame_assembly_inputs;
    let material_frame = &frontend.material_frame_inputs;
    let retained = &frontend.static_draw_lane;
    let frame = &mut frontend.render_frame_products;
    let camera = &mut frontend.camera_products;
    let sun = &mut frontend.sun_product;
    let spot = &mut frontend.spot_product;
    let world_run_surfs = retained.world_run_surfs.as_slice();
    frame.frame_id = inputs.frame_id;
    frame.camera_world = material_frame.portal.as_ref().map_or(0, |p| p.camera_world);
    frame.view_origin = material_frame.view_origin;
    frame.begin_fill();
    frame.set_world_run_surfs(world_run_surfs);
    let bank = Arc::get_mut(&mut frame.banks[frame.write]).expect("unique write bank");
    bank.camera_payload_revision = [
        frontend.xmodel_draw_lane.payload_revision,
        frontend.fx_draw_lane.payload_revision,
    ];
    bank.camera_lod = None;
    bank.camera_model_planes.clear();
    if frontend
        .dpvs_frame_visibility
        .gpu_smodel_candidates
        .is_some()
    {
        let eye = scene_state
            .prepared_scene_view
            .ready
            .then_some(scene_state.prepared_scene_view.eye.to_array());
        bank.camera_lod = frontend
            .model_lod_publication
            .frame(eye, frontend.lod_ramp_dvar.args().scale_last);
        bank.camera_model_planes
            .extend_from_slice(&frontend.dpvs_frame_visibility.frustum_planes);
    }
    frame.adopt(&mut camera.colour);
    frame.adopt(&mut camera.light);
    frame.adopt(&mut camera.emissive);
    frame.adopt(&mut camera.distortion);
    frame.adopt(&mut sun.product);
    frame.adopt(&mut spot.product);
    frame.finish_fill();

    let draws = frame
        .product(FrameProductKind::Colour)
        .camera_draw_count()
        .saturating_add(frame.product(FrameProductKind::Light).ordered_draws.len())
        .saturating_add(
            frame
                .product(FrameProductKind::Emissive)
                .camera_draw_count(),
        )
        .saturating_add(frame.product(FrameProductKind::SunShadow).sun_draw_count())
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
    scene_state: &crate::scene::RenderSceneState,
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
        let previous_sun = frontend
            .render_frame_products
            .product(FrameProductKind::SunShadow);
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
                previous_sun,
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
                frontend
                    .render_frame_products
                    .product(FrameProductKind::SpotShadow),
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
            &frontend.render_frame_products,
            &mut frontend.camera_products,
            scene_state,
        );
    });
}

#[cfg(test)]
mod spot_technique_tests {
    use super::*;

    #[test]
    fn spot_technique_is_slot_independent_with_material_fallback() {
        let light_types = [0, lighting_iw4::GFX_LIGHT_TYPE_SPOT];
        for surf_type in [0, 3] {
            for dfog in [false, true] {
                let key = dpvs_iw4::pack(dpvs_iw4::GfxDrawSurfFields {
                    scene_light_index: 1,
                    surf_type,
                    ..Default::default()
                })
                .packed;
                let base = TechType(lighting_iw4::GFX_DRAW_METHOD_LIT_BEGIN);
                let shadowed = super::super::colour_lit_technique(
                    base,
                    key,
                    &light_types,
                    dfog,
                    super::super::SunShadowReceivers::NONE,
                );
                assert_eq!(
                    shadowed.0,
                    lighting_iw4::lit_tech_type(
                        base.0,
                        surf_type,
                        lighting_iw4::GFX_LIGHT_TYPE_SPOT,
                        dfog,
                        true
                    )
                );
                let unshadowed = TechType(lighting_iw4::lit_tech_type(
                    base.0,
                    surf_type,
                    lighting_iw4::GFX_LIGHT_TYPE_SPOT,
                    dfog,
                    false,
                ));
                let mut slots = vec![None; asset_material::runtime::TECHNIQUE_SLOT_COUNT];
                slots[usize::from(unshadowed.0)] =
                    Some(asset_material::runtime::RuntimeTechnique {
                        source_selection: None,
                        flags: 0,
                        passes: vec![],
                    });
                let set = asset_material::runtime::RuntimeTechniqueSet::new(slots).unwrap();
                let (selected, result) = resolve_spot_technique(shadowed, |tech| {
                    set.technique(tech)
                        .ok_or(MaterialRefusal::TechniqueAbsent { tech_type: tech })
                });
                assert_eq!(selected, unshadowed);
                assert!(result.is_ok());
                let (selected, result) =
                    resolve_spot_technique(shadowed, |_| Ok::<_, MaterialRefusal>(()));
                assert_eq!(selected, shadowed);
                assert!(result.is_ok());
            }
        }
        let (selected, result) = resolve_spot_technique(
            TechType(lighting_iw4::TECHNIQUE_LIGHT_SPOT_SHADOW),
            |tech| {
                if tech.0 == lighting_iw4::TECHNIQUE_LIGHT_SPOT {
                    Ok(())
                } else {
                    Err(MaterialRefusal::TechniqueAbsent { tech_type: tech })
                }
            },
        );
        assert_eq!(selected, TechType(lighting_iw4::TECHNIQUE_LIGHT_SPOT));
        assert!(result.is_ok());
    }
}
