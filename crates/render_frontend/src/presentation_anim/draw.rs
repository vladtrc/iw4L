use crate::scene::{SmodelPassMaterial, XModelSurfaceDraw};
use glam::prelude::*;

pub use render_gpu::contracts::SourceRevisions;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FpvSurfaceDraw {
    pub surface: u32,
    pub material: u32,
    pub is_scope: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RemoteBodySurfaceDraw {
    pub surface: u32,
    pub material: u32,
    pub world_from_local: Mat4,
    pub lighting_handle: u32,
    pub scene_light_index: u8,
    pub reflection_probe_index: u8,
    pub scene_entnum: Option<u32>,
}

pub const FPV_PACKED_UNAVAILABLE: &str =
    "fpv GfxPackedVertex missing or count-mismatched; decoded float is not packed VB";
pub const FPV_PACKED_EMPTY_PLAN: &str = "fpv plan has no vertices";

pub const XMODEL_OBJECT_ID_BODY_BASE: u16 = 2;
pub const XMODEL_OBJECT_ID_MISSILE_BASE: u16 = 0x400;
pub const XMODEL_OBJECT_ID_ITEM_BASE: u16 = 0x500;
pub const XMODEL_OBJECT_ID_DYNENT_BASE: u16 = 0x600;

macro_rules! impl_plan_rows {
    ($plan:ty, $draw:ty $(, $rows:ident)?) => {
        impl $plan {
            pub fn draws(&self) -> &[$draw] { &self.draws }
            pub fn materials(&self) -> &[SmodelPassMaterial] { &self$(.$rows)?.materials }
            pub fn indices(&self) -> &[u32] { &self$(.$rows)?.indices }
            pub fn surface_ranges(&self) -> &[(u32, u32)] { &self$(.$rows)?.surface_ranges }
            pub fn packed_vertices(&self) -> &asset_world::PackedVertexPayload { &self$(.$rows)?.packed_vertices }
        }
    };
}

#[derive(Clone, Debug, Default)]
pub struct RemoteBodyDrawPlan {
    pub skin_jobs: Vec<render_gpu::contracts::skinning::PackedSkinJob>,
    pub(crate) decoded_n: usize,
    pub(crate) indices: Vec<u32>,
    pub(crate) surface_ranges: Vec<(u32, u32)>,
    pub(crate) materials: Vec<SmodelPassMaterial>,
    pub(crate) draws: Vec<RemoteBodySurfaceDraw>,
    pub revision: u64,
    pub generation: u64,
    pub revisions: SourceRevisions,
    pub last_packed_id: Option<u64>,
    pub last_draw_id: Option<u64>,
}

impl RemoteBodyDrawPlan {
    pub fn decoded_n(&self) -> usize {
        self.decoded_n
    }
    pub fn draws(&self) -> &[RemoteBodySurfaceDraw] {
        &self.draws
    }
    pub fn materials(&self) -> &[SmodelPassMaterial] {
        &self.materials
    }
    pub fn indices(&self) -> &[u32] {
        &self.indices
    }
    pub fn surface_ranges(&self) -> &[(u32, u32)] {
        &self.surface_ranges
    }

    pub fn clear_geometry(&mut self) {
        let had_rows = !self.draws.is_empty() || self.decoded_n != 0;
        self.skin_jobs.clear();
        self.decoded_n = 0;
        self.indices.clear();
        self.surface_ranges.clear();
        self.materials.clear();
        self.draws.clear();
        self.last_packed_id = None;
        self.last_draw_id = None;
        if had_rows {
            self.revisions.set_topology_from(&[], &[], 0);
            self.revisions.bump_surfaces();
            self.revisions.bump_draws();
            self.revisions.bump_admission();
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct ScriptGpuPlacement {
    pub source_surface: usize,
    pub first_vertex: u32,
    pub vertex_count: u32,
}

#[derive(Clone, Debug, Default)]
pub struct PackedModelRows {
    // Retain topology counts even when a malformed payload refuses GPU admission.
    pub(crate) unavailable_vertex_count: usize,
    pub(crate) indices: Vec<u32>,
    pub(crate) surface_ranges: Vec<(u32, u32)>,
    pub(crate) materials: Vec<SmodelPassMaterial>,
    pub(crate) packed_vertices: asset_world::PackedVertexPayload,
}

impl PackedModelRows {
    pub fn vertex_count(&self) -> usize {
        match &self.packed_vertices {
            asset_world::PackedVertexPayload::Iw4(rows) => rows.len(),
            asset_world::PackedVertexPayload::Unavailable { .. } => self.unavailable_vertex_count,
        }
    }

    pub fn indices(&self) -> &[u32] {
        &self.indices
    }
    pub fn surface_ranges(&self) -> &[(u32, u32)] {
        &self.surface_ranges
    }
    pub fn materials(&self) -> &[SmodelPassMaterial] {
        &self.materials
    }
    pub fn packed_vertices(&self) -> &asset_world::PackedVertexPayload {
        &self.packed_vertices
    }

    pub fn clear(&mut self) {
        self.unavailable_vertex_count = 0;
        self.indices.clear();
        self.surface_ranges.clear();
        self.materials.clear();
        self.packed_vertices = asset_world::PackedVertexPayload::Unavailable {
            source_layout: crate::presentation_anim::XMODEL_PACKED_UNAVAILABLE,
        };
    }

    pub fn topology(&self) -> u64 {
        topology_fingerprint(&self.indices, &self.surface_ranges, self.vertex_count())
    }
}

#[derive(Clone, Debug)]
pub struct ScriptModelAssetDraw {
    pub(crate) gpu_geometry_id: u64,
    pub(crate) gpu_surfaces: Vec<ScriptGpuPlacement>,
    pub key: asset_world::MapXModelAssetKey,
    pub dobj_state: xmodel_runtime::DObjSemanticState,
    pub camera_lods: Vec<Option<u8>>,
    pub surfaces: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScriptModelOwnerDraw {
    pub entity: crate::scene::WorldScriptModelHandle,
    pub current_model: asset_world::MapXModelAssetKey,
    pub object_id: u16,
}

#[derive(Clone, Debug, Default)]
pub struct ScriptModelDrawPlan {
    pub skin_jobs: Vec<render_gpu::contracts::skinning::PackedSkinJob>,
    pub(crate) rows: PackedModelRows,
    pub(crate) assets: Vec<ScriptModelAssetDraw>,
    pub(crate) owners: Vec<ScriptModelOwnerDraw>,
    pub(crate) draws: Vec<XModelSurfaceDraw>,
    pub(crate) geometry_dirty: bool,
    pub revision: u64,
    pub generation: u64,
    pub revisions: SourceRevisions,
}

macro_rules! impl_owned_plan {
    ($plan:ty, $owner:ty $(, <$gen:ident>)?) => {
        impl$(<$gen>)? $plan {
            pub fn owners(&self) -> &[$owner] { &self.owners }
            pub fn publish_frame_rows(&mut self, draws: &mut Vec<XModelSurfaceDraw>, owners: &mut Vec<$owner>) {
                if render_gpu::contracts::publish_rows(&mut self.draws, draws) | render_gpu::contracts::publish_rows(&mut self.owners, owners) {
                    self.revisions.bump_draws();
                    self.revision = self.revision.wrapping_add(1);
                }
            }
            pub fn publish_no_rows(&mut self) {
                if !self.draws.is_empty() || !self.owners.is_empty() {
                    self.draws.clear();
                    self.owners.clear();
                    self.revisions.bump_draws();
                    self.revisions.bump_admission();
                    self.revision = self.revision.wrapping_add(1);
                }
            }
            pub fn finalize_lighting(&mut self, resolved: &crate::scene::ResolvedModelLightingTable) -> Vec<u16> {
                let failed = finalize_surface_draws_lighting(resolved, &mut self.draws, &mut self.revisions);
                if !failed.is_empty() {
                    self.owners.retain(|o| !failed.contains(&o.object_id));
                }
                failed
            }
        }
    };
}

impl_plan_rows!(ScriptModelDrawPlan, XModelSurfaceDraw, rows);
impl_owned_plan!(ScriptModelDrawPlan, ScriptModelOwnerDraw);

impl ScriptModelDrawPlan {
    pub fn vertex_count(&self) -> usize {
        self.rows.vertex_count()
    }

    pub(crate) fn reset_geometry(&mut self) {
        let (revision, generation, revisions) = (self.revision, self.generation, self.revisions);
        *self = Self::default();
        (self.revision, self.generation, self.revisions) = (revision, generation, revisions);
        self.revisions.bump_surfaces();
        self.geometry_dirty = true;
    }

    pub fn asset_index(
        &self,
        key: &asset_world::MapXModelAssetKey,
        dobj_state: &xmodel_runtime::DObjSemanticState,
        camera_lods: &[Option<u8>],
    ) -> Option<usize> {
        self.assets.iter().position(|asset| {
            &asset.key == key && &asset.dobj_state == dobj_state && asset.camera_lods == camera_lods
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RigidModelOwnerDraw {
    pub object_id: u16,
    pub model: std::sync::Arc<str>,
}

pub type MissileOwnerDraw = RigidModelOwnerDraw;
pub type ItemOwnerDraw = RigidModelOwnerDraw;
pub type DynEntOwnerDraw = RigidModelOwnerDraw;

#[derive(Clone, Debug)]
pub struct ItemAssetSurface {
    pub surface: u32,
    pub material: u32,
    pub part_bits: [u32; anim_iw4::PartBits::WORDS],
    pub model: u16,
    pub lod_surface: u16,
}

impl ItemAssetSurface {
    pub fn visible(
        &self,
        hidden: &[u32; anim_iw4::PartBits::WORDS],
        stream: &[dpvs_iw4::SceneEntSkinEntry],
    ) -> bool {
        !anim_iw4::surface_hidden(&self.part_bits, hidden, 0)
            && dpvs_iw4::SceneEntSkinEntry::stream_draws(stream, self.model, self.lod_surface)
    }
}

#[derive(Clone, Debug)]
pub struct ItemAssetDraw {
    pub model: String,
    pub surfaces: Vec<ItemAssetSurface>,
}

#[derive(Clone, Debug)]
pub struct DynEntAssetDraw {
    pub key: asset_world::MapXModelAssetKey,
    pub camera_lod: Option<u8>,
    pub surfaces: Vec<(u32, u32)>,
}

#[derive(Clone, Debug)]
pub struct RigidModelDrawPlan<A = ()> {
    pub(crate) rows: PackedModelRows,
    pub(crate) assets: Vec<A>,
    pub(crate) owners: Vec<RigidModelOwnerDraw>,
    pub(crate) draws: Vec<XModelSurfaceDraw>,
    pub revision: u64,
    pub generation: u64,
    pub revisions: SourceRevisions,
}

impl<A> Default for RigidModelDrawPlan<A> {
    fn default() -> Self {
        Self {
            rows: PackedModelRows::default(),
            assets: Vec::new(),
            owners: Vec::new(),
            draws: Vec::new(),
            revision: 0,
            generation: 0,
            revisions: SourceRevisions::default(),
        }
    }
}

pub type MissileDrawPlan = RigidModelDrawPlan<()>;
pub type ItemDrawPlan = RigidModelDrawPlan<ItemAssetDraw>;
pub type DynEntDrawPlan = RigidModelDrawPlan<DynEntAssetDraw>;

impl_owned_plan!(RigidModelDrawPlan<A>, RigidModelOwnerDraw, <A>);

impl<A> RigidModelDrawPlan<A> {
    pub fn draws(&self) -> &[XModelSurfaceDraw] {
        &self.draws
    }
    pub fn materials(&self) -> &[SmodelPassMaterial] {
        self.rows.materials()
    }
    pub fn vertex_count(&self) -> usize {
        self.rows.vertex_count()
    }
    pub fn indices(&self) -> &[u32] {
        self.rows.indices()
    }
    pub fn surface_ranges(&self) -> &[(u32, u32)] {
        self.rows.surface_ranges()
    }
    pub fn packed_vertices(&self) -> &asset_world::PackedVertexPayload {
        self.rows.packed_vertices()
    }
    pub fn clear_rebuild(&mut self) {
        self.rows.clear();
    }

    pub(crate) fn reset_keeping_revisions(&mut self, bump_admission: bool) {
        let (revision, generation) = if bump_admission {
            (
                self.revision.wrapping_add(1),
                self.generation.wrapping_add(1),
            )
        } else {
            (self.revision, self.generation)
        };
        *self = Self::default();
        (self.revision, self.generation) = (revision, generation);
        if bump_admission {
            self.revisions.bump_admission();
        }
    }

    pub fn publish_rebuild(
        &mut self,
        staged: &mut Self,
        draws: &mut Vec<XModelSurfaceDraw>,
        owners: &mut Vec<RigidModelOwnerDraw>,
    ) {
        let (rows, next) = (&mut self.rows, &mut staged.rows);
        let mut geometry =
            render_gpu::contracts::publish_rows(&mut rows.indices, &mut next.indices);
        geometry |=
            render_gpu::contracts::publish_rows(&mut rows.surface_ranges, &mut next.surface_ranges);
        let materials =
            render_gpu::contracts::publish_rows(&mut rows.materials, &mut next.materials);
        // Missile poses can change packed bytes without changing topology.
        // Identical rebuilds must not invalidate retained GPU geometry.
        let packed_changed = match (&rows.packed_vertices, &next.packed_vertices) {
            (
                asset_world::PackedVertexPayload::Iw4(a),
                asset_world::PackedVertexPayload::Iw4(b),
            ) => a != b,
            (
                asset_world::PackedVertexPayload::Unavailable { .. },
                asset_world::PackedVertexPayload::Unavailable { .. },
            ) => false,
            _ => true,
        };
        geometry |= materials || rows.vertex_count() != next.vertex_count() || packed_changed;
        if materials {
            self.revisions.bump_materials();
        }
        if geometry {
            rows.unavailable_vertex_count = next.unavailable_vertex_count;
            rows.packed_vertices = std::mem::replace(
                &mut next.packed_vertices,
                asset_world::PackedVertexPayload::Unavailable {
                    source_layout: crate::presentation_anim::XMODEL_PACKED_UNAVAILABLE,
                },
            );
            self.revisions.bump_vertices();
            self.revisions.topology = rows.topology();
        }
        next.unavailable_vertex_count = 0;
        let mut changed = render_gpu::contracts::publish_rows(&mut self.draws, draws);
        changed |= render_gpu::contracts::publish_rows(&mut self.owners, owners);
        if geometry || changed {
            self.revisions.bump_draws();
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

impl DynEntDrawPlan {
    pub fn asset(
        &self,
        key: &asset_world::MapXModelAssetKey,
        camera_lod: Option<u8>,
    ) -> Option<&DynEntAssetDraw> {
        self.assets
            .iter()
            .find(|asset| &asset.key == key && asset.camera_lod == camera_lod)
    }
}

#[derive(Clone, Debug, Default)]
pub struct FpvDrawPlan {
    pub skin_jobs: Vec<render_gpu::contracts::skinning::PackedSkinJob>,
    pub(crate) decoded_n: usize,
    pub(crate) indices: Vec<u32>,
    pub(crate) surface_ranges: Vec<(u32, u32)>,
    pub(crate) materials: Vec<SmodelPassMaterial>,
    pub(crate) draws: Vec<FpvSurfaceDraw>,
    pub world_from_local: Mat4,
    pub lighting_handle: u32,
    pub visible: bool,
    pub hands_plan_n: Option<u32>,
    pub gun_plan_n: Option<u32>,
    pub scope_plan_n: Option<u32>,
    pub scope_house_plan_n: Option<u32>,
    pub scope_lens_plan_n: Option<u32>,
    pub plan_draw_n: Option<u32>,
    pub plan_skip_n: Option<u32>,
    pub drawgun: Option<i32>,
    pub scene_light_index: u8,
    pub reflection_probe_index: u8,
    pub revision: u64,
    pub generation: u64,
    pub revisions: SourceRevisions,
    pub placement_ok: bool,
    pub geometry_ok: bool,
    pub rig_generation: u64,
    pub camo: u8,
    pub(crate) packed_vertices: asset_world::PackedVertexPayload,
}

impl_plan_rows!(FpvDrawPlan, FpvSurfaceDraw);

impl FpvDrawPlan {
    #[must_use]
    pub fn admits_colour(&self) -> bool {
        self.visible && self.lighting_handle != 0 && self.drawgun != Some(0)
    }

    pub fn decoded_n(&self) -> usize {
        self.decoded_n
    }

    pub fn settle_visible(&mut self) {
        self.visible = self.geometry_ok && self.placement_ok && self.drawgun != Some(0);
    }

    pub fn finalize_lighting(&mut self, resolved: &crate::scene::ResolvedModelLightingTable) {
        use crate::scene::model_lighting::{ModelLightingOwner, ResolvedModelLighting};
        let previous = (
            self.lighting_handle,
            self.scene_light_index,
            self.reflection_probe_index,
        );
        let was_visible = self.visible;
        match resolved.get(ModelLightingOwner::Eye) {
            Some(ResolvedModelLighting::Seated {
                handle,
                scene_light_index,
                reflection_probe_index,
                ..
            }) => {
                self.lighting_handle = handle;
                self.scene_light_index = scene_light_index;
                self.reflection_probe_index = reflection_probe_index;
                if !self.draws.is_empty() {
                    self.settle_visible();
                }
            }
            Some(ResolvedModelLighting::Failed) | None => {
                self.lighting_handle = 0;
                self.visible = false;
                self.scene_light_index = 0;
                self.reflection_probe_index = 0;
            }
        }
        if was_visible != self.visible {
            self.revisions.bump_admission();
        }
        if was_visible != self.visible
            || previous
                != (
                    self.lighting_handle,
                    self.scene_light_index,
                    self.reflection_probe_index,
                )
        {
            self.revisions.bump_draws();
        }
    }
}

pub fn topology_fingerprint(indices: &[u32], ranges: &[(u32, u32)], decoded_n: usize) -> u64 {
    let mut revisions = SourceRevisions::default();
    revisions.set_topology_from(indices, ranges, decoded_n);
    revisions.topology
}

pub fn stamp_plan_geometry(revisions: &mut SourceRevisions, revision: u64, topology: u64) -> u64 {
    if revisions.topology == topology {
        return revision;
    }
    revisions.topology = topology;
    revisions.bump_draws();
    revision.wrapping_add(1)
}

pub(crate) fn finalize_surface_draws_lighting(
    resolved: &crate::scene::model_lighting::ResolvedModelLightingTable,
    draws: &mut Vec<XModelSurfaceDraw>,
    revisions: &mut SourceRevisions,
) -> Vec<u16> {
    use crate::scene::model_lighting::ResolvedModelLighting;
    let mut failed = Vec::new();
    let mut changed = false;
    for draw in draws.iter_mut() {
        let Some(request) = draw.pending_lighting.take() else {
            continue;
        };
        match resolved.get(request.owner) {
            Some(ResolvedModelLighting::Seated {
                handle,
                scene_light_index,
                reflection_probe_index,
                packed_lighting,
            }) => {
                changed |= (
                    draw.lighting_handle,
                    draw.scene_light_index,
                    draw.reflection_probe_index,
                    draw.packed_lighting,
                ) != (
                    handle,
                    scene_light_index,
                    reflection_probe_index,
                    packed_lighting,
                );
                draw.lighting_handle = handle;
                draw.scene_light_index = scene_light_index;
                draw.reflection_probe_index = reflection_probe_index;
                draw.packed_lighting = packed_lighting;
            }
            Some(ResolvedModelLighting::Failed) | None => failed.push(draw.object_id),
        }
    }
    if !failed.is_empty() {
        revisions.bump_admission();
        changed = true;
        draws.retain(|draw| !failed.contains(&draw.object_id));
    }
    if changed {
        revisions.bump_draws();
    }
    failed
}
