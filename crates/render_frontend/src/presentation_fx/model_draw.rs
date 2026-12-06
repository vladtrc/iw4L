use render_frame::{SmodelVertex, SourceRevisions};
use crate::presentation_anim::draw::finalize_surface_draws_lighting;
use crate::scene::{SmodelPassMaterial, XModelSurfaceDraw};
use std::sync::Arc;

pub const XMODEL_OBJECT_ID_FX_BASE: u16 = 0x700;

#[derive(Clone, Debug, PartialEq)]
pub struct FxModelAssetDraw {
    pub model_index: usize,
    pub lod: u8,
    pub surfaces: Vec<(u32, u32)>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct FxModelGeometry {
    pub(crate) rows: crate::presentation_anim::MergedModelRows,
    pub(crate) assets: Vec<FxModelAssetDraw>,
}

#[derive(Default)]
pub struct FxModelStaging(pub FxModelDrawPlan);

#[derive(Clone, Debug, Default)]
pub struct PreparedFxModelGeometry {
    geometry: Arc<FxModelGeometry>,
    generation: u64,
}

impl From<FxModelDrawPlan> for PreparedFxModelGeometry {
    fn from(plan: FxModelDrawPlan) -> Self {
        Self {
            geometry: plan.geometry,
            generation: plan.generation,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FxModelDrawPlan {
    pub(crate) geometry: Arc<FxModelGeometry>,
    pub(crate) draws: Vec<XModelSurfaceDraw>,
    pub generated: u32,
    pub skipped_no_catalog: u32,
    pub skipped_no_pose: u32,
    pub skipped_no_lod: u32,
    pub skipped_culled: u32,
    pub skipped_no_material: u32,
    pub skipped_no_lighting: u32,
    pub skipped_render_fx_flags: u32,
    pub revision: u64,
    pub generation: u64,
    pub revisions: SourceRevisions,
}

impl FxModelDrawPlan {
    pub fn draws(&self) -> &[XModelSurfaceDraw] { &self.draws }
    pub fn push_draw(&mut self, draw: XModelSurfaceDraw) { self.draws.push(draw); }
    pub fn materials(&self) -> &[SmodelPassMaterial] { self.geometry.rows.materials() }
    pub fn vertices(&self) -> &[SmodelVertex] { self.geometry.rows.vertices() }
    pub fn indices(&self) -> &[u32] { self.geometry.rows.indices() }
    pub fn surface_ranges(&self) -> &[(u32, u32)] { self.geometry.rows.surface_ranges() }
    pub fn packed_vertices(&self) -> &asset_world::PackedVertexPayload { self.geometry.rows.packed_vertices() }

    pub fn packed_exact(&self) -> bool {
        matches!(
            self.geometry.rows.packed_vertices(),
            asset_world::PackedVertexPayload::Iw4(rows) if rows.len() == self.geometry.rows.vertices().len()
        )
    }

    pub fn clear(&mut self) {
        self.draws.clear();
        self.generated = 0;
        self.skipped_no_catalog = 0;
        self.skipped_no_pose = 0;
        self.skipped_no_lod = 0;
        self.skipped_culled = 0;
        self.skipped_no_material = 0;
        self.skipped_no_lighting = 0;
        self.skipped_render_fx_flags = 0;
    }

    pub fn use_prepared(&mut self, prepared: &PreparedFxModelGeometry) {
        self.geometry = Arc::clone(&prepared.geometry);
        self.generation = prepared.generation;
    }

    pub fn publish_rebuild(&mut self, staged: &mut Self) {
        self.generation = staged.generation;
        let geometry = !Arc::ptr_eq(&self.geometry, &staged.geometry);
        if geometry {
            self.geometry = Arc::clone(&staged.geometry);
            self.revisions.topology = self.geometry.rows.topology();
            self.revisions.bump_packed_write(&mut self.revision);
        }
        if render_frame::publish_rows(&mut self.draws, &mut staged.draws) || geometry {
            self.revisions.bump_draws();
        }
        self.generated = staged.generated;
        self.skipped_no_catalog = staged.skipped_no_catalog;
        self.skipped_no_pose = staged.skipped_no_pose;
        self.skipped_no_lod = staged.skipped_no_lod;
        self.skipped_culled = staged.skipped_culled;
        self.skipped_no_material = staged.skipped_no_material;
        self.skipped_no_lighting = staged.skipped_no_lighting;
        self.skipped_render_fx_flags = staged.skipped_render_fx_flags;
    }

    pub fn asset(&self, model_index: usize, lod: u8) -> Option<&FxModelAssetDraw> {
        self.geometry
            .assets
            .iter()
            .find(|asset| asset.model_index == model_index && asset.lod == lod)
    }

    pub fn finalize_lighting(&mut self, resolved: &crate::scene::ResolvedModelLightingTable) {
        let mut failed =
            finalize_surface_draws_lighting(resolved, &mut self.draws, &mut self.revisions);
        if !failed.is_empty() {
            failed.sort_unstable();
            failed.dedup();
            self.skipped_no_lighting = self.skipped_no_lighting.saturating_add(failed.len() as u32);
        }
    }
}

pub fn fx_model_packed_mismatch(
    surfaces: &[crate::presentation_anim::fpv_pose::PosedModelSurface],
) -> Option<(usize, usize, usize)> {
    surfaces.iter().find_map(|surface| {
        let decoded = surface.mesh.positions.len();
        let packed = surface.packed_vertices.len();
        (packed != decoded).then_some((surface.surface_index, packed, decoded))
    })
}

pub fn append_fx_model_asset(
    plan: &mut FxModelDrawPlan,
    model_index: usize,
    lod: u8,
    surfaces: &[crate::presentation_anim::fpv_pose::PosedModelSurface],
    materials: &[Option<SmodelPassMaterial>],
) -> Vec<(u32, u32)> {
    let geometry = Arc::make_mut(&mut plan.geometry);
    let asset_surfaces = geometry.rows.append_posed(surfaces, materials);
    geometry.assets.push(FxModelAssetDraw {
        model_index,
        lod,
        surfaces: asset_surfaces.clone(),
    });
    let mut rev = plan.revision;
    plan.revisions.topology = geometry.rows.topology();
    plan.revisions.bump_packed_write(&mut rev);
    plan.revision = rev;
    asset_surfaces
}
