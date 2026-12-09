use crate::presentation_fx::drawsurf::{FxCodeMeshPlan, FxParticleCloudPlan, GfxMarkMeshPlan};
use crate::presentation_fx::entity_marks::EntityMarks;
use crate::presentation_fx::fire_occurrence::PresentedFireFx;
use crate::presentation_fx::host::{
    FxCameraOrigin, FxMarkDvars, FxWorldColorImages, HostFxDlights, HostFxPostLights, HostFxSystem,
    LaserDvars, PreparedFxCatalog, PreparedFxElemInfos, PreparedFxModels, PreparedImpactFx,
    PresentedVehicleFx,
};
use crate::presentation_fx::model_draw::{
    FxModelDrawPlan, FxModelStaging, PreparedFxModelGeometry,
};
use crate::presentation_fx::tracer::{PreparedTracers, TracerDrawGate, TracerWorld};

#[derive(Default)]
pub struct RenderFxState {
    // App-scoped
    pub mark_dvars: FxMarkDvars,
    pub laser_dvars: LaserDvars,
    pub(crate) last_half_res_particles: Option<bool>,

    // Timeline-scoped (cleared on exit_timeline_scope and exit_match_scope)
    pub(crate) createfx_booted: bool,
    pub(crate) impact_miss_def_warned: bool,
    pub host_fx_system: HostFxSystem,
    pub host_fx_dlights: HostFxDlights,
    pub host_fx_post_lights: HostFxPostLights,
    pub tracer_draw_gate: TracerDrawGate,
    pub tracer_world: TracerWorld,
    pub entity_marks: EntityMarks,
    pub presented_fire_fx: PresentedFireFx,
    pub model_staging: FxModelStaging,
    pub verts_scratch: fx::FxGenerateVertsOut,
    pub sprite_batches: std::collections::HashMap<(usize, bool), Vec<usize>>,
    pub sprite_batch_spares: Vec<Vec<usize>>,
    pub(crate) sprite_names:
        std::collections::HashMap<(u16, u8), (std::sync::Arc<str>, std::sync::Arc<str>)>,
    pub visibility_blocker_scratch: crate::presentation_fx::present::VisibilityBlockerAdds,

    // Match-scoped (cleared on exit_match_scope)
    pub code_mesh_plan: FxCodeMeshPlan,
    pub particle_cloud_plan: FxParticleCloudPlan,
    pub mark_mesh_plan: GfxMarkMeshPlan,
    pub prepared_elem_infos: PreparedFxElemInfos,
    pub camera_origin: FxCameraOrigin,
    pub world_color_images: FxWorldColorImages,
    pub presented_vehicle_fx: PresentedVehicleFx,
    pub model_draw_plan: FxModelDrawPlan,
    pub prepared_model_geometry: Option<PreparedFxModelGeometry>,

    // Staged match resources (staged by session::match_apply, promoted on enter_match_scope)
    pub prepared_catalog: Option<PreparedFxCatalog>,
    pub staged_catalog: Option<PreparedFxCatalog>,
    pub prepared_models: Option<PreparedFxModels>,
    pub staged_models: Option<PreparedFxModels>,
    pub prepared_impact_fx: Option<PreparedImpactFx>,
    pub staged_impact_fx: Option<PreparedImpactFx>,
    pub prepared_tracers: Option<PreparedTracers>,
    pub staged_tracers: Option<PreparedTracers>,
}

impl RenderFxState {
    pub fn stage_match_assets(
        &mut self,
        catalog: PreparedFxCatalog,
        models: PreparedFxModels,
        impact_fx: PreparedImpactFx,
        tracers: PreparedTracers,
    ) {
        self.staged_catalog = Some(catalog);
        self.staged_models = Some(models);
        self.staged_impact_fx = Some(impact_fx);
        self.staged_tracers = Some(tracers);
    }

    pub fn enter_match_scope(&mut self) {
        if let Some(catalog) = self.staged_catalog.take() {
            self.sprite_names.clear();
            self.prepared_catalog = Some(catalog);
        }
        if let Some(models) = self.staged_models.take() {
            self.prepared_models = Some(models);
        }
        if let Some(impact) = self.staged_impact_fx.take() {
            self.prepared_impact_fx = Some(impact);
        }
        if let Some(tracers) = self.staged_tracers.take() {
            self.prepared_tracers = Some(tracers);
        }
    }

    pub fn discard_staging(&mut self, retiring: &mut frame::Retiring) {
        if let Some(catalog) = self.staged_catalog.take() {
            retiring.hand_over(catalog);
        }
        if let Some(models) = self.staged_models.take() {
            retiring.hand_over(models);
        }
        if let Some(impact) = self.staged_impact_fx.take() {
            retiring.hand_over(impact);
        }
        if let Some(tracers) = self.staged_tracers.take() {
            retiring.hand_over(tracers);
        }
    }

    pub fn exit_timeline_scope(&mut self) {
        self.createfx_booted = false;
        self.impact_miss_def_warned = false;
        self.host_fx_system = HostFxSystem::default();
        self.host_fx_dlights = HostFxDlights::default();
        self.host_fx_post_lights = HostFxPostLights::default();
        self.tracer_draw_gate = TracerDrawGate::default();
        self.tracer_world = TracerWorld::default();
        self.entity_marks = EntityMarks::default();
        self.presented_fire_fx = PresentedFireFx::default();
        self.model_staging = FxModelStaging::default();
        self.verts_scratch = fx::FxGenerateVertsOut::default();
        self.sprite_batches.clear();
        self.sprite_batch_spares.clear();
        self.visibility_blocker_scratch.clear();
        self.sprite_names.clear();
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        self.exit_timeline_scope();
        self.discard_staging(retiring);
        if let Some(catalog) = self.prepared_catalog.take() {
            retiring.hand_over(catalog);
        }
        if let Some(models) = self.prepared_models.take() {
            retiring.hand_over(models);
        }
        if let Some(impact) = self.prepared_impact_fx.take() {
            retiring.hand_over(impact);
        }
        if let Some(tracers) = self.prepared_tracers.take() {
            retiring.hand_over(tracers);
        }
        if let Some(geom) = self.prepared_model_geometry.take() {
            retiring.hand_over(geom);
        }
        self.code_mesh_plan = FxCodeMeshPlan::default();
        self.particle_cloud_plan = FxParticleCloudPlan::default();
        self.mark_mesh_plan = GfxMarkMeshPlan::default();
        self.prepared_elem_infos = PreparedFxElemInfos::default();
        self.camera_origin = FxCameraOrigin::default();
        self.world_color_images = FxWorldColorImages::default();
        self.presented_vehicle_fx = PresentedVehicleFx::default();
        self.model_draw_plan = FxModelDrawPlan::default();
        self.last_half_res_particles = None;
    }
}
