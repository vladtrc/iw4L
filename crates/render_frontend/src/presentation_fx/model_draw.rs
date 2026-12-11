use crate::presentation_anim::draw::finalize_surface_draws_lighting;
use crate::scene::{SmodelPassMaterial, XModelSurfaceDraw};
use render_gpu::contracts::SourceRevisions;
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
    pub(crate) rows: crate::presentation_anim::PackedModelRows,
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
    pub revision: u64,
    pub generation: u64,
    pub revisions: SourceRevisions,
}

impl FxModelDrawPlan {
    pub fn draws(&self) -> &[XModelSurfaceDraw] {
        &self.draws
    }
    pub fn push_draw(&mut self, draw: XModelSurfaceDraw) {
        self.draws.push(draw);
    }
    pub fn materials(&self) -> &[SmodelPassMaterial] {
        self.geometry.rows.materials()
    }
    pub fn vertex_count(&self) -> usize {
        self.geometry.rows.vertex_count()
    }
    pub fn indices(&self) -> &[u32] {
        self.geometry.rows.indices()
    }
    pub fn surface_ranges(&self) -> &[(u32, u32)] {
        self.geometry.rows.surface_ranges()
    }
    pub fn packed_vertices(&self) -> &asset_world::PackedVertexPayload {
        self.geometry.rows.packed_vertices()
    }

    pub fn packed_exact(&self) -> bool {
        matches!(
            self.geometry.rows.packed_vertices(),
            asset_world::PackedVertexPayload::Iw4(rows) if rows.len() == self.vertex_count()
        )
    }

    pub fn clear(&mut self) {
        self.draws.clear();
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
        if render_gpu::contracts::publish_rows(&mut self.draws, &mut staged.draws) || geometry {
            self.revisions.bump_draws();
        }
    }

    pub fn asset(&self, model_index: usize, lod: u8) -> Option<&FxModelAssetDraw> {
        self.geometry
            .assets
            .iter()
            .find(|asset| asset.model_index == model_index && asset.lod == lod)
    }

    pub fn finalize_lighting(&mut self, resolved: &crate::scene::ResolvedModelLightingTable) {
        let _ = finalize_surface_draws_lighting(resolved, &mut self.draws, &mut self.revisions);
    }
}

pub fn fx_model_packed_mismatch(
    surfaces: &[crate::presentation_anim::fpv_pose::PosedModelSurface],
) -> Option<(usize, usize, usize)> {
    surfaces.iter().find_map(|surface| {
        let decoded = surface.vert_n;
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
