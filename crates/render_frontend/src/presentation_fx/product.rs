use frame::pose::LocalPose;
use fx::{FxGenerateVertsOut, GfxMarkMesh};
use fx_iw4::FxPostLight;

use crate::presentation_fx::present::FxVertsGaps;
use crate::presentation_fx::tracer::TracerWorld;

#[derive(Debug)]
pub enum FxUnavailableCause {
    CatalogAbsent,
}

pub struct FxGeneratedFrame {
    pub out: FxGenerateVertsOut,
    pub verts_gaps: FxVertsGaps,
    pub mark_mesh: Option<std::sync::Arc<GfxMarkMesh>>,
    pub post_lights: Vec<FxPostLight>,
    pub tracers: TracerWorld,
    pub cam_tf: LocalPose,
    pub frustum_planes: [[f32; 4]; 6],
    pub frustum_plane_count: usize,
    pub clip_from_world: Option<[f32; 16]>,
    pub tan_half_fov: Option<(f32, f32)>,
    pub world_present: bool,
}

#[expect(
    clippy::large_enum_variant,
    reason = "The frame product is moved once into its consumer and stays inline."
)]
pub enum FxFrameOutcome {
    Generated(FxGeneratedFrame),
    Unavailable(FxUnavailableCause),
}

pub fn clear_fx_owned_plans(
    plan: &mut crate::presentation_fx::FxCodeMeshPlan,
    spark: &mut crate::presentation_fx::FxParticleCloudPlan,
    marks: &mut crate::presentation_fx::GfxMarkMeshPlan,
) {
    plan.clear();
    spark.clear_draws();
    marks.clear();
}

pub fn publish_empty_fx_owned_plans(
    plan: &mut crate::presentation_fx::FxCodeMeshPlan,
    spark: &mut crate::presentation_fx::FxParticleCloudPlan,
) {
    plan.bump();
    plan.publish_share();
    spark.bump();
    spark.publish_share();
}
