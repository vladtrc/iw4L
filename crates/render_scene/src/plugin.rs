use frame::Tracked;

use crate::camera_state::ClearColor;
use crate::{
    ActiveSceneCamera, DynAtPointLookup, HostGfxScene, LodRampSkinnedDvar,
    ModelLightingAtlasTileWrites, ModelLightingRequests, NativeGpuResources, NativeTextureViews,
    PortalRenderControls, PreparedSceneView, PreparedSunShadowFrame, PublishedCellVis, RLockPvs,
    RSubwindowDvar, RZnearDepthhackDvar, RZnearDvar, ResolvedModelLightingTable, SceneCameras,
    SceneEntSkinInputs, SceneEntSurfaceCache, SimCamera, SkinFailure, SkinSupport, SmEnableDvar,
    SmSunEnableDvar, SpotShadowEntityOriginTrack, SpotShadowSceneOccupancy, TessMaterials,
    WorldDpvsCells, WorldDynEntStore, WorldModelLightingAtlas, WorldPresentAck, WorldPresentFacts,
    WorldScriptModelStore,
};

#[derive(Default)]
pub struct RenderSceneState {
    // App-scoped GPU & camera state
    pub gpu: Option<NativeGpuResources>,
    pub texture_views: NativeTextureViews,
    pub clear_color: ClearColor,
    pub cameras: SceneCameras,
    pub sim_camera: SimCamera,
    pub prepared_scene_view: PreparedSceneView,
    pub lod_ramp_skinned_dvar: LodRampSkinnedDvar,
    pub r_znear: RZnearDvar,
    pub r_znear_depthhack: RZnearDepthhackDvar,
    pub r_subwindow: RSubwindowDvar,
    pub r_lock_pvs: RLockPvs,
    pub portal_controls: PortalRenderControls,
    pub sm_enable: SmEnableDvar,
    pub sm_sun_enable: SmSunEnableDvar,
    pub skin_support: Option<SkinSupport>,

    // Match-scoped scene state
    pub host_gfx_scene: HostGfxScene,
    pub prepared_sun_shadow_frame: PreparedSunShadowFrame,
    pub model_lighting_atlas_writes: ModelLightingAtlasTileWrites,
    pub model_lighting_atlas: Option<WorldModelLightingAtlas>,
    pub dyn_atpoint_lookup: DynAtPointLookup,
    pub world_dpvs_cells: WorldDpvsCells,
    pub published_cell_vis: PublishedCellVis,
    pub tess_materials: Tracked<TessMaterials>,
    pub world_present_facts: WorldPresentFacts,
    pub spot_shadow_occupancy: SpotShadowSceneOccupancy,
    pub spot_shadow_origin_track: SpotShadowEntityOriginTrack,
    pub scene_ent_skin_inputs: SceneEntSkinInputs,
    pub scene_ent_surface_cache: SceneEntSurfaceCache,
    pub model_lighting_requests: ModelLightingRequests,
    pub resolved_model_lighting: ResolvedModelLightingTable,
    pub script_models: WorldScriptModelStore,
    pub dyn_ents: WorldDynEntStore,
    pub active_camera: ActiveSceneCamera,
    pub skin_failure: SkinFailure,
    pub world_present_ack: WorldPresentAck,
}

impl RenderSceneState {
    pub fn set_gpu(&mut self, gpu: &gpu_core::device::GpuRuntime) {
        self.gpu = Some(NativeGpuResources::from_runtime(gpu));
    }

    pub fn device(&self) -> Option<&crate::NativeDevice> {
        self.gpu.as_ref().map(|g| &g.device)
    }

    pub fn queue(&self) -> Option<&crate::NativeQueue> {
        self.gpu.as_ref().map(|g| &g.queue)
    }

    pub fn adapter(&self) -> Option<&crate::NativeAdapter> {
        self.gpu.as_ref().map(|g| &g.adapter)
    }

    pub fn adapter_info(&self) -> Option<&crate::NativeAdapterInfo> {
        self.gpu.as_ref().map(|g| &g.adapter_info)
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        retiring.hand_over(std::mem::take(&mut self.host_gfx_scene));
        retiring.hand_over(std::mem::take(&mut self.prepared_sun_shadow_frame));
        retiring.hand_over(std::mem::take(&mut self.model_lighting_atlas_writes));
        if let Some(atlas) = self.model_lighting_atlas.take() {
            retiring.hand_over(atlas);
        }
        retiring.hand_over(std::mem::take(&mut self.dyn_atpoint_lookup));
        retiring.hand_over(std::mem::take(&mut self.world_dpvs_cells));
        retiring.hand_over(std::mem::take(&mut self.published_cell_vis));
        retiring.hand_over(std::mem::take(self.tess_materials.get_mut()));
        self.world_present_facts = WorldPresentFacts::default();
        retiring.hand_over(std::mem::take(&mut self.spot_shadow_occupancy));
        retiring.hand_over(std::mem::take(&mut self.spot_shadow_origin_track));
        retiring.hand_over(std::mem::take(&mut self.scene_ent_skin_inputs));
        retiring.hand_over(std::mem::take(&mut self.scene_ent_surface_cache));
        retiring.hand_over(std::mem::take(&mut self.model_lighting_requests));
        retiring.hand_over(std::mem::take(&mut self.resolved_model_lighting));
        retiring.hand_over(std::mem::take(&mut self.script_models));
        retiring.hand_over(std::mem::take(&mut self.dyn_ents));
        self.active_camera = ActiveSceneCamera::default();
        self.skin_failure = SkinFailure::default();
        self.world_present_ack = WorldPresentAck::default();
    }
}
