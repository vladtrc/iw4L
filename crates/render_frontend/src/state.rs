use crate::adapters::anim::dyn_ent::DynEntBrushPrimaryLightVis;
use crate::adapters::anim::dyn_ent_brush::{
    DynEntBrushCellBits, SceneEntCellBits, SceneEntCellCache,
};
use crate::adapters::anim::dyn_ent_wake::{DynEntPresentationCheckpoint, DynEntWakeBroadphase};
use crate::adapters::fx::flame::FlameStreams;
use crate::adapters::fx::system::{
    BulletHitFx, PendingTagFx, ScriptFxRows, TrackerLight, WeaponFireFx,
};
use crate::adapters::motion_tracker::MotionTracker;
use crate::assemble::drawsurf::dof::{DepthOfField, DofDvars, DofFrame, GlowDvars};
use crate::assemble::drawsurf::film_vision_view::{AppliedVision, FilmVisionView};
use crate::assemble::drawsurf::fog::{FogDvars, MapFrameFog, ScriptFogPresentation};
use crate::assemble::drawsurf::frame_products::{
    CameraProducts, ColourDrawMethod, DistortionSettings, FrameAssemblyInputs, MaterialFrameInputs,
    MaterialGeneration, RenderFrameProducts, SpotProduct, StaticSunCasters, SunProduct,
};
use crate::assemble::drawsurf::list::DrawSurfList;
use crate::assemble::drawsurf::lit_draw_method::{
    DrawMethodDfog, MapPrimaryLightTypes, SpotShadowMapLights, SunShadowMapPresent,
    SunShadowUnmatchedLights,
};
use crate::assemble::drawsurf::retained_list::{
    FxDrawLane, StaticDrawLane, SunShadowCasterPlan, XModelDrawLane,
};
use crate::assemble::drawsurf::spot_shadow_casters::SpotShadowCasterPlan;
use crate::assemble::drawsurf::sun_effects::{SunEffectsCameraTrack, SunEffectsFrameInput};
use crate::assemble::drawsurf::sun_shadow::SunShadowStaging;
use crate::assemble::drawsurf::tess::glass::{GfxGlassMeshPlan, GlassTable};
use crate::assemble::drawsurf::tess::sky::SkyModelDrawPlan;
use crate::assemble::drawsurf::tess::smodel::SmodelGpuPlan;
use crate::assemble::drawsurf::tess::world::WorldDrawGpuPlan;
use crate::assemble::drawsurf::tess::xmodel::XModelDrawPlan;
use crate::assemble::drawsurf::water_sheeting::WaterSheetingView;
use crate::assemble::drawsurf::{
    MapDirPrimaryLight, MapOutdoor, MapPrimaryLights, MapSunEffects, MapT5SunParseExposure,
    MapT5TreeScatter, RuntimeImageHandles,
};
use crate::prepare::scene::cull::{DpvsFrameStats, PortalCullScratch};
use crate::prepare::scene::model_lighting_cache::WorldModelLightingCache;
use crate::prepare::scene::smodel_geom_cache::{
    FrontendWorkerCmds, LodRampDvar, PretessDvar, SmcEnableDvar, WorldStaticModelCache,
};
use crate::prepare::scene::smodel_lighting::WorldSmodelLighting;
use crate::prepare::scene::spawn::{SkinLimitsChecked, WorldSpawnJob};
use crate::prepare::scene::world::WorldScene;
use crate::prepare::scene::world_gpu::{
    GpuLoadProgress, GpuSubmitDemand, PipelineDemandTracker, WorldGpuReady,
};
use crate::prepare::scene::world_images::ResidentGpuImages;

#[derive(Clone, Copy, Default)]
pub struct RenderFrontendAssets<'a> {
    pub weapons: Option<&'a frame::Tracked<assets::PreparedWeapons>>,
    pub models: Option<&'a frame::Tracked<assets::PreparedModelContent>>,
    pub load: Option<&'a assets::LoadRuntime>,
}

#[derive(Default)]
pub struct RenderFrontendState {
    // App-scoped settings, dvars, and cross-match GPU caches
    pub colour_draw_method: ColourDrawMethod,
    pub smc_enable_dvar: SmcEnableDvar,
    pub pretess_dvar: PretessDvar,
    pub lod_ramp_dvar: LodRampDvar,
    pub fog_dvars: FogDvars,
    pub dof_dvars: DofDvars,
    pub glow_dvars: GlowDvars,
    pub dof_frame: DofFrame,
    pub film_vision_view: FilmVisionView,
    pub(crate) applied_vision: AppliedVision,
    pub water_sheeting_view: WaterSheetingView,
    pub resident_gpu_images: ResidentGpuImages,
    pub(crate) dpvs_portal_budget: render_frame::portal_budget::PortalBudget,
    pub(crate) dpvs_portal_scratch: PortalCullScratch,
    pub(crate) dpvs_portal_occlusion: render_frame::portal_occlusion::PortalOcclusionHistory,
    pub(crate) logged_script_model_gaps: bool,
    pub(crate) logged_dpvs_stats: bool,
    pub(crate) sun_shadow_previous_world: Option<usize>,

    // Timeline-scoped state (cleared on exit_timeline_scope and exit_match_scope)
    pub depth_of_field: DepthOfField,
    pub(crate) sun_effects_camera_track: SunEffectsCameraTrack,
    pub(crate) flame_streams: FlameStreams,
    pub(crate) tracker_light: TrackerLight,
    pub(crate) script_fx_rows: ScriptFxRows,
    pub(crate) pending_tag_fx: PendingTagFx,
    pub(crate) motion_tracker: MotionTracker,
    pub glass_table: GlassTable,

    // Match-scoped state (cleared on exit_match_scope)
    pub world_scene: Option<WorldScene>,
    pub staged_world_scene: Option<WorldScene>,
    pub prepared_scene_models: Option<frame::Tracked<assets::PreparedSceneModels>>,
    pub world_spawn_job: WorldSpawnJob,
    pub(crate) skin_limits_checked: SkinLimitsChecked,
    pub world_gpu_ready: WorldGpuReady,
    pub gpu_submit_demand: GpuSubmitDemand,
    pub pipeline_demand_tracker: PipelineDemandTracker,
    pub gpu_load_progress: GpuLoadProgress,

    pub dpvs_frame_stats: DpvsFrameStats,
    pub frontend_worker_cmds: FrontendWorkerCmds,
    pub world_smodel_lighting: Option<WorldSmodelLighting>,
    pub world_static_model_cache: Option<WorldStaticModelCache>,
    pub world_model_lighting_cache: Option<WorldModelLightingCache>,
    pub runtime_image_handles: Option<RuntimeImageHandles>,

    pub dyn_ent_brush_cell_bits: DynEntBrushCellBits,
    pub dyn_ent_brush_primary_light_vis: DynEntBrushPrimaryLightVis,
    pub scene_ent_cell_bits: SceneEntCellBits,
    pub(crate) scene_ent_cell_cache: SceneEntCellCache,
    pub(crate) drain_dpvs_last_atlas_world: Option<usize>,
    pub dyn_ent_wake_broadphase: DynEntWakeBroadphase,
    pub(crate) dyn_ent_presentation_checkpoint: DynEntPresentationCheckpoint,
    pub(crate) dyn_ent_impacts_cursor: frame::JournalCursor,
    pub(crate) dyn_ent_reconstruct_cursor: frame::JournalCursor,
    pub(crate) anim_dobj_scene_submissions_cursor: frame::JournalCursor,
    pub(crate) weapon_fire_fx: frame::EventJournal<WeaponFireFx>,
    pub(crate) weapon_fire_fx_cursor: frame::JournalCursor,
    pub(crate) bullet_hit_fx: frame::EventJournal<BulletHitFx>,
    pub(crate) bullet_hit_fx_cursor: frame::JournalCursor,

    pub drawsurf_list: DrawSurfList,
    pub static_draw_lane: StaticDrawLane,
    pub xmodel_draw_lane: XModelDrawLane,
    pub fx_draw_lane: FxDrawLane,
    pub render_frame_products: RenderFrameProducts,
    pub material_generation: MaterialGeneration,
    pub material_frame_inputs: MaterialFrameInputs,
    pub frame_assembly_inputs: FrameAssemblyInputs,
    pub camera_products: CameraProducts,
    pub distortion_settings: DistortionSettings,
    pub sun_product: SunProduct,
    pub spot_product: SpotProduct,
    pub(crate) static_sun_casters: StaticSunCasters,
    pub(crate) sun_shadow_staging: SunShadowStaging,

    pub map_frame_fog: Option<MapFrameFog>,
    pub(crate) script_fog_presentation: ScriptFogPresentation,
    pub map_dir_primary_light: Option<MapDirPrimaryLight>,
    pub map_t5_sun_parse_exposure: Option<MapT5SunParseExposure>,
    pub map_t5_tree_scatter: Option<MapT5TreeScatter>,
    pub map_outdoor: Option<MapOutdoor>,
    pub map_sun_effects: MapSunEffects,
    pub sun_effects_frame_input: SunEffectsFrameInput,
    pub map_primary_light_types: MapPrimaryLightTypes,
    pub map_primary_lights: MapPrimaryLights,
    pub draw_method_dfog: DrawMethodDfog,
    pub sun_shadow_map_present: SunShadowMapPresent,
    pub sun_shadow_unmatched_lights: SunShadowUnmatchedLights,
    pub spot_shadow_map_lights: SpotShadowMapLights,
    pub sun_shadow_caster_plan: SunShadowCasterPlan,
    pub spot_shadow_caster_plan: SpotShadowCasterPlan,

    pub world_draw_gpu_plan: Option<WorldDrawGpuPlan>,
    pub smodel_gpu_plan: Option<SmodelGpuPlan>,
    pub sky_model_draw_plan: Option<SkyModelDrawPlan>,
    pub xmodel_draw_plan: XModelDrawPlan,
    pub glass_mesh_plan: GfxGlassMeshPlan,
}

impl RenderFrontendState {
    pub fn stage_world_scene(&mut self, scene: WorldScene) {
        self.staged_world_scene = Some(scene);
    }

    pub fn advance_journals(&mut self) {
        self.weapon_fire_fx.advance();
        self.bullet_hit_fx.advance();
    }

    pub fn enter_match_scope(&mut self, scene_state: &mut render_scene::RenderSceneState) {
        if let Some(scene) = self.staged_world_scene.take() {
            self.world_scene = Some(scene);
        }
        if let Some(scene) = self.world_scene.as_ref() {
            scene.publish_dyn_atpoint(&mut scene_state.dyn_atpoint_lookup);
            scene.publish_dpvs_cells(&mut scene_state.world_dpvs_cells);
        }
    }

    pub fn enter_timeline_scope(&self, fx: &mut render_fx::RenderFxState) {
        crate::adapters::fx::system::reset_timeline_fx(fx, self.world_scene.as_ref());
    }

    pub fn discard_staging(&mut self, retiring: &mut frame::Retiring) {
        if let Some(scene) = self.staged_world_scene.take() {
            retiring.hand_over(scene);
        }
    }

    pub fn exit_timeline_scope(&mut self) {
        self.depth_of_field = DepthOfField::default();
        self.sun_effects_camera_track = SunEffectsCameraTrack::default();
        self.flame_streams = FlameStreams::default();
        self.tracker_light = TrackerLight::default();
        self.script_fx_rows = ScriptFxRows::default();
        self.pending_tag_fx = PendingTagFx::default();
        self.motion_tracker = MotionTracker::default();
        self.glass_table = GlassTable::default();
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        self.exit_timeline_scope();
        self.discard_staging(retiring);
        if let Some(scene) = self.world_scene.take() {
            retiring.hand_over(scene);
        }
        if let Some(models) = self.prepared_scene_models.take() {
            retiring.hand_over(models);
        }
        if let Some(plan) = self.world_draw_gpu_plan.take() {
            retiring.hand_over(plan);
        }
        if let Some(plan) = self.smodel_gpu_plan.take() {
            retiring.hand_over(plan);
        }
        if let Some(plan) = self.sky_model_draw_plan.take() {
            retiring.hand_over(plan);
        }
        if let Some(lighting) = self.world_smodel_lighting.take() {
            retiring.hand_over(lighting);
        }
        if let Some(cache) = self.world_static_model_cache.take() {
            retiring.hand_over(cache);
        }
        if let Some(cache) = self.world_model_lighting_cache.take() {
            retiring.hand_over(cache);
        }
        if let Some(handles) = self.runtime_image_handles.take() {
            retiring.hand_over(handles);
        }
        retiring.hand_over(std::mem::take(&mut self.world_spawn_job));
        retiring.hand_over(std::mem::take(&mut self.material_generation));
        retiring.hand_over(std::mem::take(&mut self.material_frame_inputs));
        retiring.hand_over(std::mem::take(&mut self.frame_assembly_inputs));
        retiring.hand_over(std::mem::take(&mut self.xmodel_draw_plan));
        retiring.hand_over(std::mem::take(&mut self.glass_mesh_plan));
        retiring.hand_over(std::mem::take(&mut self.render_frame_products));
        retiring.hand_over(std::mem::take(&mut self.camera_products));
        retiring.hand_over(std::mem::take(&mut self.sun_product));
        retiring.hand_over(std::mem::take(&mut self.spot_product));
        retiring.hand_over(std::mem::take(&mut self.static_draw_lane));
        retiring.hand_over(std::mem::take(&mut self.xmodel_draw_lane));
        retiring.hand_over(std::mem::take(&mut self.fx_draw_lane));
        retiring.hand_over(std::mem::take(&mut self.sun_shadow_caster_plan));
        retiring.hand_over(std::mem::take(&mut self.spot_shadow_caster_plan));
        self.skin_limits_checked = SkinLimitsChecked::default();
        self.world_gpu_ready = WorldGpuReady::default();
        self.gpu_submit_demand = GpuSubmitDemand::default();
        self.pipeline_demand_tracker = PipelineDemandTracker::default();
        self.gpu_load_progress = GpuLoadProgress::default();
        self.dpvs_frame_stats = DpvsFrameStats::default();
        self.frontend_worker_cmds = FrontendWorkerCmds::default();
        self.dyn_ent_brush_cell_bits = DynEntBrushCellBits::default();
        self.dyn_ent_brush_primary_light_vis = DynEntBrushPrimaryLightVis::default();
        self.scene_ent_cell_bits = SceneEntCellBits::default();
        self.scene_ent_cell_cache = SceneEntCellCache::default();
        self.drain_dpvs_last_atlas_world = None;
        self.dyn_ent_wake_broadphase = DynEntWakeBroadphase::default();
        self.dyn_ent_presentation_checkpoint = DynEntPresentationCheckpoint::default();
        self.dyn_ent_impacts_cursor = frame::JournalCursor::default();
        self.dyn_ent_reconstruct_cursor = frame::JournalCursor::default();
        self.anim_dobj_scene_submissions_cursor = frame::JournalCursor::default();
        self.weapon_fire_fx.clear();
        self.weapon_fire_fx_cursor = frame::JournalCursor::default();
        self.bullet_hit_fx.clear();
        self.bullet_hit_fx_cursor = frame::JournalCursor::default();
        self.drawsurf_list = DrawSurfList::default();
        self.distortion_settings = DistortionSettings::default();
        self.static_sun_casters = StaticSunCasters::default();
        self.sun_shadow_staging = SunShadowStaging::default();
        self.map_frame_fog = None;
        self.script_fog_presentation = ScriptFogPresentation::default();
        self.map_dir_primary_light = None;
        self.map_t5_sun_parse_exposure = None;
        self.map_t5_tree_scatter = None;
        self.map_outdoor = None;
        self.map_sun_effects = MapSunEffects::default();
        self.sun_effects_frame_input = SunEffectsFrameInput::default();
        self.map_primary_light_types = MapPrimaryLightTypes::default();
        self.map_primary_lights = MapPrimaryLights::default();
        self.draw_method_dfog = DrawMethodDfog::default();
        self.sun_shadow_map_present = SunShadowMapPresent::default();
        self.sun_shadow_unmatched_lights = SunShadowUnmatchedLights::default();
        self.spot_shadow_map_lights = SpotShadowMapLights::default();
    }
}
