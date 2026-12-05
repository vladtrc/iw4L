use crate::drawsurf::{FxCodeMeshPlan, FxParticleCloudPlan, GfxMarkMeshPlan};
use crate::entity_marks::EntityMarks;
use crate::fire_occurrence::PresentedFireFx;
use crate::host::{
    CombatFxDump, FxCameraOrigin, FxDumpRequest, FxJournalCursor, FxMarkDvars, FxWorldColorImages,
    HostFxDlights, HostFxPostLights, HostFxSystem, LaserDvars, PreparedFxCatalog,
    PreparedFxElemInfos, PreparedFxModels, PreparedImpactFx, PresentedVehicleFx,
};
use crate::model_draw::{FxModelDrawPlan, FxModelStaging, PreparedFxModelGeometry};
use crate::tracer::{PreparedTracers, TracerDrawGate, TracerWorld};

pub struct RenderFxState {
    // App-scoped
    pub mark_dvars: FxMarkDvars,
    pub laser_dvars: LaserDvars,
    pub(crate) last_half_res_particles: Option<bool>,

    // Timeline-scoped (cleared on exit_timeline_scope and exit_match_scope)
    pub journal_cursor: FxJournalCursor,
    pub host_fx_system: HostFxSystem,
    pub host_fx_dlights: HostFxDlights,
    pub host_fx_post_lights: HostFxPostLights,
    pub tracer_draw_gate: TracerDrawGate,
    pub tracer_world: TracerWorld,
    pub entity_marks: EntityMarks,
    pub presented_fire_fx: PresentedFireFx,
    pub model_staging: FxModelStaging,

    // Match-scoped (cleared on exit_match_scope)
    pub code_mesh_plan: FxCodeMeshPlan,
    pub particle_cloud_plan: FxParticleCloudPlan,
    pub mark_mesh_plan: GfxMarkMeshPlan,
    pub combat_fx_dump: CombatFxDump,
    pub prepared_elem_infos: PreparedFxElemInfos,
    pub camera_origin: FxCameraOrigin,
    pub world_color_images: FxWorldColorImages,
    pub dump_request: FxDumpRequest,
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

impl Default for RenderFxState {
    fn default() -> Self {
        Self {
            mark_dvars: FxMarkDvars::default(),
            laser_dvars: LaserDvars::default(),
            last_half_res_particles: None,
            journal_cursor: FxJournalCursor::default(),
            host_fx_system: HostFxSystem::default(),
            host_fx_dlights: HostFxDlights::default(),
            host_fx_post_lights: HostFxPostLights::default(),
            tracer_draw_gate: TracerDrawGate::default(),
            tracer_world: TracerWorld::default(),
            entity_marks: EntityMarks::default(),
            presented_fire_fx: PresentedFireFx::default(),
            model_staging: FxModelStaging::default(),
            code_mesh_plan: FxCodeMeshPlan::default(),
            particle_cloud_plan: FxParticleCloudPlan::default(),
            mark_mesh_plan: GfxMarkMeshPlan::default(),
            combat_fx_dump: CombatFxDump::default(),
            prepared_elem_infos: PreparedFxElemInfos::default(),
            camera_origin: FxCameraOrigin::default(),
            world_color_images: FxWorldColorImages::default(),
            dump_request: FxDumpRequest::default(),
            presented_vehicle_fx: PresentedVehicleFx::default(),
            model_draw_plan: FxModelDrawPlan::default(),
            prepared_model_geometry: None,
            prepared_catalog: None,
            staged_catalog: None,
            prepared_models: None,
            staged_models: None,
            prepared_impact_fx: None,
            staged_impact_fx: None,
            prepared_tracers: None,
            staged_tracers: None,
        }
    }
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
        self.journal_cursor = FxJournalCursor::default();
        self.host_fx_system = HostFxSystem::default();
        self.host_fx_dlights = HostFxDlights::default();
        self.host_fx_post_lights = HostFxPostLights::default();
        self.tracer_draw_gate = TracerDrawGate::default();
        self.tracer_world = TracerWorld::default();
        self.entity_marks = EntityMarks::default();
        self.presented_fire_fx = PresentedFireFx::default();
        self.model_staging = FxModelStaging::default();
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
        self.combat_fx_dump = CombatFxDump::default();
        self.prepared_elem_infos = PreparedFxElemInfos::default();
        self.camera_origin = FxCameraOrigin::default();
        self.world_color_images = FxWorldColorImages::default();
        self.dump_request = FxDumpRequest::default();
        self.presented_vehicle_fx = PresentedVehicleFx::default();
        self.model_draw_plan = FxModelDrawPlan::default();
        self.last_half_res_particles = None;
    }
}
