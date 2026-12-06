use crate::presentation_anim::geometry::install_retained_packed;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use glam::prelude::*;

use super::smodel::{PackedVertexRefusal, SmodelPassMaterial};

pub use crate::presentation_anim::{
    BODY_PACKED_UNAVAILABLE, DynEntAssetDraw, DynEntDrawPlan, DynEntOwnerDraw,
    FPV_PACKED_EMPTY_PLAN, FPV_PACKED_UNAVAILABLE, FpvDrawPlan, FpvSurfaceDraw, ItemAssetDraw,
    ItemDrawPlan, ItemOwnerDraw, MissileDrawPlan, MissileOwnerDraw, RemoteBodyDrawPlan,
    RemoteBodySurfaceDraw, ScriptModelAssetDraw, ScriptModelDrawPlan, ScriptModelOwnerDraw,
    XMODEL_OBJECT_ID_BODY_BASE, XMODEL_OBJECT_ID_DYNENT_BASE, XMODEL_OBJECT_ID_ITEM_BASE,
    XMODEL_OBJECT_ID_MISSILE_BASE, XMODEL_PACKED_EMPTY_PLAN, XMODEL_PACKED_UNAVAILABLE,
};
pub use crate::presentation_anim::{
    BodyPackedSession, append_dynent_asset, append_dynent_surfaces, append_item_surfaces,
    append_missile_surfaces, append_remote_body_cpu_blob, append_script_model_asset,
    authored_lit_xmodel_pass_material, body_lit_pass_material, bound_lit_xmodel_pass_material,
    finish_remote_body_draw_plan, install_body_packed_session, push_remote_body_cpu_draw,
    retain_script_model_assets, take_body_packed_session,
};
pub use crate::presentation_fx::{
    FxModelAssetDraw, FxModelDrawPlan, XMODEL_OBJECT_ID_FX_BASE, append_fx_model_asset,
};
pub use crate::scene::{XModelColourRefusal, XModelSurfaceDraw};
pub use render_frame::XMODEL_OBJECT_ID_VIEWMODEL;

type SkyInput<'a> = Option<(
    &'a super::sky::SkyModelDrawPlan,
    Vec3,
    Option<&'a render_frame::PortalView>,
)>;

static EMPTY_PACKED_PAYLOAD: asset_world::PackedVertexPayload =
    asset_world::PackedVertexPayload::Unavailable {
        source_layout: XMODEL_PACKED_UNAVAILABLE,
    };

#[derive(Clone, Debug, Default)]
pub struct XModelDrawPlan {
    pub skin_jobs: Vec<render_frame::skinning::PackedSkinJob>,
    pub decoded_n: usize,
    pub indices: Vec<u32>,
    pub surface_ranges: Vec<(u32, u32)>,
    pub materials: Vec<SmodelPassMaterial>,
    pub draws: Vec<XModelSurfaceDraw>,
    pub fx_object_id_exhausted: u32,
    pub revision: u64,
    pub topology_revision: u64,
    pub packed_vertices: asset_world::PackedVertexPayload,
    pub packed_share: Option<Arc<Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>>>,
    published_packed: Option<PackedContentKey>,
    pub index_share: Option<Arc<Vec<u32>>>,
    pub range_share: Option<Arc<Vec<(u32, u32)>>>,
    packed_banks: super::ShareBanks<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
    index_banks: super::ShareBanks<u32>,
    range_banks: super::ShareBanks<(u32, u32)>,
    last_input: Option<XModelMergeStamp>,
    last_topology: Option<XModelTopologyKey>,
    concat_layout: bool,
    last_admitted: u8,
}

impl XModelDrawPlan {
    pub fn clear(&mut self) {
        self.skin_jobs.clear();
        self.decoded_n = 0;
        self.indices.clear();
        self.surface_ranges.clear();
        self.materials.clear();
        self.draws.clear();
        self.fx_object_id_exhausted = 0;
        self.packed_share = None;
        self.index_share = None;
        self.range_share = None;
        self.last_input = None;
        self.last_topology = None;
        self.concat_layout = false;
        self.last_admitted = 0;
        self.packed_vertices = asset_world::PackedVertexPayload::Unavailable {
            source_layout: XMODEL_PACKED_UNAVAILABLE,
        };
    }

    pub fn packed_rows(&self) -> Option<&[[u8; asset_iw4::size::GFX_PACKED_VERTEX]]> {
        if let Some(share) = self.packed_share.as_ref() {
            return Some(share.as_slice());
        }
        match &self.packed_vertices {
            asset_world::PackedVertexPayload::Iw4(rows) => Some(rows.as_slice()),
            asset_world::PackedVertexPayload::Unavailable { .. } => None,
        }
    }

    pub fn index_rows(&self) -> &[u32] {
        super::published_rows(&self.index_share)
    }

    pub fn range_rows(&self) -> &[(u32, u32)] {
        super::published_rows(&self.range_share)
    }

    pub fn exact_packed_vertices(
        &self,
    ) -> Result<&[[u8; asset_iw4::size::GFX_PACKED_VERTEX]], PackedVertexRefusal> {
        let table_stride =
            asset_iw4::vertex_decl::stream_extent(asset_iw4::vertex_decl::PACKED_VERTEX_TYPE, 0);
        if table_stride != Some(asset_iw4::size::GFX_PACKED_VERTEX as u16) {
            return Err(PackedVertexRefusal::StrideMismatch { table_stride });
        }
        let Some(vertices) = self.packed_rows() else {
            let source_layout = match &self.packed_vertices {
                asset_world::PackedVertexPayload::Unavailable { source_layout } => *source_layout,
                asset_world::PackedVertexPayload::Iw4(_) => XMODEL_PACKED_UNAVAILABLE,
            };
            return Err(PackedVertexRefusal::ForeignLayout { source_layout });
        };
        if vertices.len() != self.decoded_n {
            return Err(PackedVertexRefusal::VertexCountMismatch {
                packed: vertices.len(),
                decoded: self.decoded_n,
            });
        }
        Ok(vertices)
    }

    fn publish_topology_shares(
        &mut self,
        prev_index: Option<Arc<Vec<u32>>>,
        prev_range: Option<Arc<Vec<(u32, u32)>>>,
    ) {
        let indices_same = prev_index.as_ref().is_some_and(|p| p.as_slice() == self.indices.as_slice());
        let ranges_same = prev_range.as_ref().is_some_and(|p| p.as_slice() == self.surface_ranges.as_slice());
        self.index_banks.put_write(std::mem::take(&mut self.indices));
        self.range_banks.put_write(std::mem::take(&mut self.surface_ranges));
        if indices_same && ranges_same {
            self.index_share = prev_index;
            self.range_share = prev_range;
            return;
        }
        self.topology_revision = self.topology_revision.wrapping_add(1);
        self.index_share = Some(self.index_banks.published());
        self.range_share = Some(self.range_banks.published());
    }

    fn publish_packed(
        &mut self,
        prev: Option<Arc<Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>>>,
        packed_ok: bool,
        packed: Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
        stamp: &XModelMergeStamp,
    ) {
        let key = packed_ok.then(|| PackedContentKey {
            generation: stamp.topology.generation,
            admission: stamp.topology.admission,
            occupancy: stamp.topology.occupancy,
            admitted: self.last_admitted,
            rows: packed.len(),
            vertices: stamp.vertices,
        });
        let payload = install_retained_packed(
            packed_ok,
            packed,
            self.decoded_n,
            XMODEL_PACKED_EMPTY_PLAN,
            XMODEL_PACKED_UNAVAILABLE,
        );
        match payload {
            asset_world::PackedVertexPayload::Iw4(rows) => {
                let resident = key.is_some() && self.published_packed == key;
                self.packed_banks.put_write(rows);
                match prev.as_ref().filter(|_| resident) {
                    Some(prev) => self.packed_share = Some(Arc::clone(prev)),
                    None => {
                        self.revision = self.revision.wrapping_add(1);
                        self.packed_share = Some(self.packed_banks.published());
                        self.published_packed = key;
                    }
                }
                self.packed_vertices = asset_world::PackedVertexPayload::Unavailable {
                    source_layout: XMODEL_PACKED_UNAVAILABLE,
                };
            }
            other => {
                if prev.is_some() {
                    self.revision = self.revision.wrapping_add(1);
                }
                self.packed_share = None;
                self.published_packed = None;
                self.packed_vertices = other;
            }
        }
    }
}

#[must_use]
fn fpv_scene_colour(fpv: &FpvDrawPlan, scene: Option<&crate::GfxScene>) -> bool {
    fpv.admits_colour() && scene.is_some_and(|s| s.scene_dobj_live(crate::SCENE_VIEWMODEL_ENTNUM))
}

#[must_use]
fn scene_ent_admitted(scene: Option<&crate::GfxScene>, entnum: Option<u32>) -> bool {
    match entnum {
        None => true,
        Some(n) => scene.is_some_and(|s| s.scene_ent_live(n) && !s.scene_ent_skips_draw(n)),
    }
}

#[must_use]
fn script_draw_admitted(scene: Option<&crate::GfxScene>, draw: &XModelSurfaceDraw) -> bool {
    scene_ent_admitted(scene, draw.scene_entnum)
        || (draw.colour_refusal.is_some()
            && draw.scene_entnum.is_some_and(|n| scene.is_some_and(|s| s.scene_ent_hidden(n))))
}

const PRODUCER_COUNT: usize = 8;
const ADMIT_BODY: u8 = 1 << 0;
const ADMIT_FPV: u8 = 1 << 1;
const ADMIT_SCRIPT: u8 = 1 << 2;
const ADMIT_MISSILE: u8 = 1 << 3;
const ADMIT_ITEM: u8 = 1 << 4;
const ADMIT_FX: u8 = 1 << 5;
const ADMIT_DYNENT: u8 = 1 << 6;
const ADMIT_SKY: u8 = 1 << 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct XModelTopologyKey {
    generation: [u64; PRODUCER_COUNT],
    topology: [u64; PRODUCER_COUNT],
    admission: [u64; PRODUCER_COUNT],
    occupancy: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct XModelMergeStamp {
    topology: XModelTopologyKey,
    vertices: [u64; PRODUCER_COUNT],
    materials: [u64; PRODUCER_COUNT],
    draws: [u64; PRODUCER_COUNT],
    producer_revision: [u64; PRODUCER_COUNT],
    fpv_world: [u32; 16],
    fpv_lighting: u32,
    fpv_scene_light: u8,
    fpv_probe: u8,
    fpv_visible: bool,
    fpv_drawgun: Option<i32>,
    fpv_colour: bool,
    sky_eye: Option<[u32; 3]>,
}

impl XModelMergeStamp {
    fn concat_draws_changed(self, other: &Self) -> bool {
        self.draws != other.draws
            || self.materials != other.materials
            || self.fpv_world != other.fpv_world
            || self.fpv_lighting != other.fpv_lighting
            || self.fpv_scene_light != other.fpv_scene_light
            || self.fpv_probe != other.fpv_probe
            || self.fpv_visible != other.fpv_visible
            || self.fpv_drawgun != other.fpv_drawgun
            || self.fpv_colour != other.fpv_colour
            || self.sky_eye != other.sky_eye
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PackedContentKey {
    generation: [u64; PRODUCER_COUNT],
    admission: [u64; PRODUCER_COUNT],
    occupancy: u64,
    admitted: u8,
    rows: usize,
    vertices: [u64; PRODUCER_COUNT],
}

#[derive(Clone, Copy)]
struct ProducerSlot<'a> {
    admit: u8,
    generation: u64,
    revisions: render_frame::SourceRevisions,
    producer_revision: u64,
    geom: XModelGeometrySource<'a>,
    compact: bool,
}

macro_rules! producer_slot {
    ($admit:expr, $plan:expr, $decoded_n:expr, $compact:expr) => {
        ProducerSlot {
            admit: $admit,
            generation: $plan.generation,
            revisions: $plan.revisions,
            producer_revision: $plan.revision,
            geom: XModelGeometrySource {
                decoded_n: $decoded_n,
                indices: $plan.indices(),
                surface_ranges: $plan.surface_ranges(),
                materials: $plan.materials(),
                packed_payload: $plan.packed_vertices(),
            },
            compact: $compact,
        }
    };
}

#[derive(Clone, Copy)]
pub struct XModelProducers<'a> {
    pub fpv: &'a FpvDrawPlan,
    pub bodies: &'a RemoteBodyDrawPlan,
    pub scripts: &'a ScriptModelDrawPlan,
    pub missiles: &'a MissileDrawPlan,
    pub items: &'a ItemDrawPlan,
    pub fx_models: &'a FxModelDrawPlan,
    pub dynents: &'a DynEntDrawPlan,
}

impl<'a> XModelProducers<'a> {
    fn slots(self, sky: Option<&'a super::sky::SkyModelDrawPlan>) -> [ProducerSlot<'a>; PRODUCER_COUNT] {
        let sky_slot = ProducerSlot {
            admit: ADMIT_SKY,
            generation: sky.map_or(0, |s| s.generation),
            revisions: sky.map_or_else(render_frame::SourceRevisions::default, |s| s.revisions),
            producer_revision: 0,
            geom: sky.map_or(
                XModelGeometrySource {
                    decoded_n: 0,
                    indices: &[],
                    surface_ranges: &[],
                    materials: &[],
                    packed_payload: &EMPTY_PACKED_PAYLOAD,
                },
                |s| XModelGeometrySource {
                    decoded_n: s.geometry.smodel_vertex_count as usize,
                    indices: s.geometry.indices(),
                    surface_ranges: s.geometry.surface_ranges(),
                    materials: &s.geometry.materials,
                    packed_payload: &s.geometry.packed_vertices,
                },
            ),
            compact: true,
        };
        [
            producer_slot!(ADMIT_BODY, self.bodies, self.bodies.decoded_n(), false),
            producer_slot!(ADMIT_FPV, self.fpv, self.fpv.decoded_n(), false),
            producer_slot!(ADMIT_SCRIPT, self.scripts, self.scripts.vertex_count(), false),
            producer_slot!(ADMIT_MISSILE, self.missiles, self.missiles.vertices().len(), true),
            producer_slot!(ADMIT_ITEM, self.items, self.items.vertices().len(), true),
            producer_slot!(ADMIT_FX, self.fx_models, self.fx_models.vertices().len(), false),
            producer_slot!(ADMIT_DYNENT, self.dynents, self.dynents.vertices().len(), true),
            sky_slot,
        ]
    }

    fn merge_stamp(
        self,
        slots: &[ProducerSlot<'_>; PRODUCER_COUNT],
        scene: Option<&crate::GfxScene>,
        sky: SkyInput<'_>,
    ) -> XModelMergeStamp {
        let fpv_colour = fpv_scene_colour(self.fpv, scene);
        let mut occupancy = DefaultHasher::new();
        fpv_colour.hash(&mut occupancy);
        for d in self.bodies.draws() {
            scene_ent_admitted(scene, d.scene_entnum).hash(&mut occupancy);
        }
        for d in self.scripts.draws() {
            script_draw_admitted(scene, d).hash(&mut occupancy);
        }
        for d in self.missiles.draws() {
            scene_ent_admitted(scene, d.scene_entnum).hash(&mut occupancy);
        }
        for d in self.items.draws() {
            scene_ent_admitted(scene, d.scene_entnum).hash(&mut occupancy);
        }
        (!self.fx_models.draws().is_empty()).hash(&mut occupancy);
        (!self.dynents.draws().is_empty()).hash(&mut occupancy);
        XModelMergeStamp {
            topology: XModelTopologyKey {
                generation: slots.map(|s| s.generation),
                topology: slots.map(|s| s.revisions.topology),
                admission: slots.map(|s| s.revisions.admission),
                occupancy: occupancy.finish(),
            },
            vertices: slots.map(|s| s.revisions.vertices),
            materials: slots.map(|s| s.revisions.materials),
            draws: slots.map(|s| s.revisions.draws),
            producer_revision: slots.map(|s| s.producer_revision),
            fpv_world: self.fpv.world_from_local.to_cols_array().map(f32::to_bits),
            fpv_lighting: self.fpv.lighting_handle,
            fpv_scene_light: self.fpv.scene_light_index,
            fpv_probe: self.fpv.reflection_probe_index,
            fpv_visible: self.fpv.visible,
            fpv_drawgun: self.fpv.drawgun,
            fpv_colour,
            sky_eye: sky.map(|(_, eye, _)| [eye.x.to_bits(), eye.y.to_bits(), eye.z.to_bits()]),
        }
    }

    fn collect_draws(
        self,
        scene: Option<&crate::GfxScene>,
        sky: SkyInput<'_>,
    ) -> ([Vec<XModelSurfaceDraw>; PRODUCER_COUNT], u32) {
        let mut next_body_object = XMODEL_OBJECT_ID_BODY_BASE;
        let body_draws = self
            .bodies
            .draws()
            .iter()
            .filter(|d| scene_ent_admitted(scene, d.scene_entnum))
            .map(|d| {
                let object_id = next_body_object;
                next_body_object = next_body_object.saturating_add(1);
                skinned_surface_draw(
                    d.surface,
                    d.material,
                    d.world_from_local,
                    d.lighting_handle,
                    object_id,
                    d.scene_light_index,
                    d.reflection_probe_index,
                    false,
                    d.scene_entnum,
                    d.scene_entnum,
                )
            })
            .collect();
        let fpv_draws = if fpv_scene_colour(self.fpv, scene) {
            self.fpv
                .draws()
                .iter()
                .map(|d| {
                    skinned_surface_draw(
                        d.surface,
                        d.material,
                        self.fpv.world_from_local,
                        self.fpv.lighting_handle,
                        XMODEL_OBJECT_ID_VIEWMODEL,
                        self.fpv.scene_light_index,
                        self.fpv.reflection_probe_index,
                        d.is_scope,
                        Some(crate::SCENE_VIEWMODEL_ENTNUM),
                        None,
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let (fx_draws, fx_exhausted) = dense_fx_object_ids(
            self.fx_models.draws(),
            self.dynents.draws().iter().map(|d| d.object_id).max(),
        );
        (
            [
                body_draws,
                fpv_draws,
                self.scripts.draws().iter().copied().filter(|d| script_draw_admitted(scene, d)).collect(),
                self.missiles.draws().iter().copied().filter(|d| scene_ent_admitted(scene, d.scene_entnum)).collect(),
                self.items.draws().iter().copied().filter(|d| scene_ent_admitted(scene, d.scene_entnum)).collect(),
                fx_draws,
                self.dynents.draws().to_vec(),
                sky.map(|(s, eye, view)| s.draws_at(eye, view).collect()).unwrap_or_default(),
            ],
            fx_exhausted,
        )
    }

    pub fn merge_into(self, merged: &mut XModelDrawPlan, scene: Option<&crate::GfxScene>, sky: SkyInput<'a>) {
        let slots = self.slots(sky.map(|(s, _, _)| s));
        let stamp = self.merge_stamp(&slots, scene, sky);
        if merged.last_input == Some(stamp) {
            publish_skin_jobs(merged, self.fpv, self.bodies, self.scripts);
            return;
        }
        if merged.last_topology == Some(stamp.topology) && merged.concat_layout {
            let prev = merged.last_input;
            if prev.is_none_or(|p| p.vertices != stamp.vertices) {
                let prev_packed = merged.packed_share.take();
                let mut packed = merged.packed_banks.take_write();
                let mut packed_ok = true;
                let expected: usize = slots
                    .iter()
                    .filter(|s| merged.last_admitted & s.admit != 0 && s.geom.decoded_n != 0)
                    .map(|s| packed_row_count(s.geom.packed_payload))
                    .sum();
                packed.clear();
                packed.reserve(expected);
                for s in &slots {
                    if merged.last_admitted & s.admit != 0 {
                        append_packed_source(&mut packed, &mut packed_ok, s.geom.packed_payload, s.geom.decoded_n);
                    }
                }
                merged.publish_packed(prev_packed, packed_ok, packed, &stamp);
            }
            if prev.is_none_or(|p| p.concat_draws_changed(&stamp)) {
                merged.draws.clear();
                merged.materials.clear();
                let mut range_base = 0u32;
                let (slot_draws, fx_exhausted) = self.collect_draws(scene, sky);
                merged.fx_object_id_exhausted = fx_exhausted;
                for (slot, draws) in slots.iter().zip(slot_draws) {
                    if draws.is_empty() {
                        continue;
                    }
                    let mat_base = merged.materials.len() as u32;
                    merged.materials.extend_from_slice(slot.geom.materials);
                    for mut d in draws {
                        d.surface = d.surface.saturating_add(range_base);
                        d.material = d.material.saturating_add(mat_base);
                        merged.draws.push(d);
                    }
                    range_base = range_base.saturating_add(slot.geom.surface_ranges.len() as u32);
                }
            }
            merged.last_input = Some(stamp);
            publish_skin_jobs(merged, self.fpv, self.bodies, self.scripts);
            return;
        }

        let prev_packed = merged.packed_share.take();
        let prev_index = merged.index_share.take();
        let prev_range = merged.range_share.take();
        let mut packed = merged.packed_banks.take_write();
        packed.clear();
        let indices = merged.index_banks.take_write();
        let ranges = merged.range_banks.take_write();
        merged.clear();
        merged.indices = indices;
        merged.surface_ranges = ranges;
        merged.indices.clear();
        merged.surface_ranges.clear();
        merged.concat_layout = true;

        packed.reserve(slots.iter().map(|s| packed_row_count(s.geom.packed_payload)).sum());
        let mut packed_ok = true;
        let mut admitted = 0u8;
        let (slot_draws, fx_exhausted) = self.collect_draws(scene, sky);
        merged.fx_object_id_exhausted = fx_exhausted;
        for (slot, draws) in slots.iter().zip(slot_draws) {
            if slot.geom.append(merged, &mut packed, &mut packed_ok, draws, slot.compact) {
                admitted |= slot.admit;
            }
        }
        merged.last_admitted = admitted;
        merged.publish_packed(prev_packed, packed_ok, packed, &stamp);
        merged.publish_topology_shares(prev_index, prev_range);
        merged.last_input = Some(stamp);
        merged.last_topology = Some(stamp.topology);
        publish_skin_jobs(merged, self.fpv, self.bodies, self.scripts);
    }
}

fn publish_skin_jobs(
    merged: &mut XModelDrawPlan,
    fpv: &FpvDrawPlan,
    bodies: &RemoteBodyDrawPlan,
    scripts: &ScriptModelDrawPlan,
) {
    merged.skin_jobs.clear();
    let mut base = 0usize;
    for (admit, count, jobs) in [
        (ADMIT_BODY, bodies.decoded_n(), bodies.skin_jobs.as_slice()),
        (ADMIT_FPV, fpv.decoded_n(), fpv.skin_jobs.as_slice()),
        (ADMIT_SCRIPT, scripts.vertex_count(), scripts.skin_jobs.as_slice()),
    ] {
        if merged.last_admitted & admit == 0 {
            continue;
        }
        for job in jobs {
            let mut job = job.clone();
            job.destination = u32::try_from(base)
                .expect("xmodel vertex base fits u32")
                .checked_add(job.destination)
                .expect("xmodel skin destination fits u32");
            merged.skin_jobs.push(job);
        }
        base = base.checked_add(count).expect("xmodel vertex base overflow");
    }
}

fn dense_fx_object_ids(
    draws: &[XModelSurfaceDraw],
    max_non_fx: Option<u16>,
) -> (Vec<XModelSurfaceDraw>, u32) {
    let mut next = match max_non_fx {
        Some(max_id) => max_id.checked_add(1).map(|id| id.max(XMODEL_OBJECT_ID_FX_BASE)),
        None => Some(XMODEL_OBJECT_ID_FX_BASE),
    };
    let (mut previous_source, mut current, mut exhausted) = (None, None, 0u32);
    let mut dense = Vec::with_capacity(draws.len());
    for draw in draws {
        if previous_source != Some(draw.object_id) {
            previous_source = Some(draw.object_id);
            current = next;
            next = next.and_then(|id| id.checked_add(1));
        }
        let Some(object_id) = current else {
            exhausted = exhausted.saturating_add(1);
            continue;
        };
        dense.push(XModelSurfaceDraw { object_id, ..*draw });
    }
    (dense, exhausted)
}

#[allow(clippy::too_many_arguments)]
fn skinned_surface_draw(
    surface: u32,
    material: u32,
    world_from_local: Mat4,
    lighting_handle: u32,
    object_id: u16,
    scene_light_index: u8,
    reflection_probe_index: u8,
    is_scope: bool,
    scene_entnum: Option<u32>,
    body_client: Option<u32>,
) -> XModelSurfaceDraw {
    XModelSurfaceDraw {
        surface,
        material,
        world_from_local,
        lighting_handle,
        pending_lighting: None,
        colour_refusal: None,
        object_id,
        scene_light_index,
        reflection_probe_index,
        packed_lighting: None,
        is_scope,
        scene_entnum,
        body_client,
        caster_bound: None,
    }
}

fn packed_row_count(payload: &asset_world::PackedVertexPayload) -> usize {
    match payload {
        asset_world::PackedVertexPayload::Iw4(rows) => rows.len(),
        asset_world::PackedVertexPayload::Unavailable { .. } => 0,
    }
}

fn append_packed_source(
    packed: &mut Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
    packed_ok: &mut bool,
    payload: &asset_world::PackedVertexPayload,
    decoded_count: usize,
) {
    if !*packed_ok || decoded_count == 0 {
        return;
    }
    match payload {
        asset_world::PackedVertexPayload::Iw4(vertices) if vertices.len() == decoded_count => {
            packed.extend_from_slice(vertices);
        }
        _ => {
            *packed_ok = false;
            packed.clear();
        }
    }
}

#[derive(Clone, Copy)]
struct XModelGeometrySource<'a> {
    decoded_n: usize,
    indices: &'a [u32],
    surface_ranges: &'a [(u32, u32)],
    materials: &'a [SmodelPassMaterial],
    packed_payload: &'a asset_world::PackedVertexPayload,
}

impl XModelGeometrySource<'_> {
    fn append(
        self,
        merged: &mut XModelDrawPlan,
        packed: &mut Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
        packed_ok: &mut bool,
        draws: Vec<XModelSurfaceDraw>,
        compact: bool,
    ) -> bool {
        if draws.is_empty() {
            return false;
        }
        if compact {
            let mut used = vec![false; self.surface_ranges.len()];
            for d in &draws {
                if let Some(slot) = used.get_mut(d.surface as usize) {
                    *slot = true;
                }
            }
            if used.is_empty() || !used.iter().all(|&live| live) {
                self.compact_admitted(merged, packed, packed_ok, &used, draws);
                return true;
            }
        }
        let vert_base = merged.decoded_n as u32;
        let index_base = merged.indices.len() as u32;
        let range_base = merged.surface_ranges.len() as u32;
        let mat_base = merged.materials.len() as u32;
        merged.decoded_n = merged.decoded_n.saturating_add(self.decoded_n);
        merged.indices.reserve(self.indices.len());
        merged.indices.extend(self.indices.iter().map(|&i| i.saturating_add(vert_base)));
        merged
            .surface_ranges
            .extend(self.surface_ranges.iter().map(|&(s, c)| (s.saturating_add(index_base), c)));
        merged.materials.extend_from_slice(self.materials);
        for mut d in draws {
            d.surface = d.surface.saturating_add(range_base);
            d.material = d.material.saturating_add(mat_base);
            merged.draws.push(d);
        }
        append_packed_source(packed, packed_ok, self.packed_payload, self.decoded_n);
        true
    }

    fn compact_admitted(
        self,
        merged: &mut XModelDrawPlan,
        packed: &mut Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
        packed_ok: &mut bool,
        used_surfaces: &[bool],
        draws: Vec<XModelSurfaceDraw>,
    ) {
        let source_rows = match self.packed_payload {
            asset_world::PackedVertexPayload::Iw4(rows) if rows.len() == self.decoded_n => {
                Some(rows.as_slice())
            }
            _ => {
                if self.decoded_n != 0 {
                    *packed_ok = false;
                    packed.clear();
                }
                None
            }
        };
        const UNMAPPED: u32 = u32::MAX;
        let mut vert_remap = vec![UNMAPPED; self.decoded_n];
        let mut surf_remap = vec![UNMAPPED; self.surface_ranges.len()];
        let vert_base = merged.decoded_n as u32;
        let mut new_verts = 0u32;
        for (si, &(start, count)) in self.surface_ranges.iter().enumerate() {
            if !used_surfaces.get(si).copied().unwrap_or(false) {
                continue;
            }
            let start = start as usize;
            let Some(span) = self.indices.get(start..start.saturating_add(count as usize)) else {
                continue;
            };
            let new_start = merged.indices.len() as u32;
            for &old in span {
                let old = old as usize;
                let Some(slot) = vert_remap.get_mut(old) else { continue };
                if *slot == UNMAPPED {
                    *slot = vert_base.saturating_add(new_verts);
                    if *packed_ok && let Some(rows) = source_rows {
                        packed.push(rows[old]);
                    }
                    new_verts = new_verts.saturating_add(1);
                }
                merged.indices.push(*slot);
            }
            surf_remap[si] = merged.surface_ranges.len() as u32;
            merged.surface_ranges.push((new_start, count));
        }
        let mut mat_remap = vec![UNMAPPED; self.materials.len()];
        let mut used_mat = vec![false; self.materials.len()];
        for d in &draws {
            if let Some(slot) = used_mat.get_mut(d.material as usize) {
                *slot = true;
            }
        }
        for (mi, &live) in used_mat.iter().enumerate() {
            if live {
                mat_remap[mi] = merged.materials.len() as u32;
                merged.materials.push(self.materials[mi].clone());
            }
        }
        merged.decoded_n = merged.decoded_n.saturating_add(new_verts as usize);
        merged.concat_layout = false;
        for mut d in draws {
            if let Some(&mapped) = surf_remap.get(d.surface as usize) && mapped != UNMAPPED {
                d.surface = mapped;
            }
            if let Some(&mapped) = mat_remap.get(d.material as usize) && mapped != UNMAPPED {
                d.material = mapped;
            }
            merged.draws.push(d);
        }
    }
}

pub fn apply_resolved_xmodel_lighting(
    anim: &mut crate::presentation_anim::RenderAnimState,
    scene_state: &crate::scene::RenderSceneState,
) {
    let resolved = &scene_state.resolved_model_lighting;
    let _ = anim.script_model_draw_plan.finalize_lighting(resolved);
    anim.item_draw_plan.finalize_lighting(resolved);
    anim.missile_draw_plan.finalize_lighting(resolved);
    anim.dyn_ent_draw_plan.finalize_lighting(resolved);
    anim.fpv_draw_plan.finalize_lighting(resolved);
}

pub fn apply_resolved_fx_model_lighting(
    fx: &mut crate::presentation_fx::RenderFxState,
    scene_state: &crate::scene::RenderSceneState,
) {
    fx.model_draw_plan.finalize_lighting(&scene_state.resolved_model_lighting);
}
