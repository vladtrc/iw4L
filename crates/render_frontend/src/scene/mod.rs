pub use render_gpu::contracts::{SkinFailure, SkinSupport, WorldPresentAck};
pub mod camera;
pub mod dpvs_cells;
pub mod dyn_atpoint;
pub use frame::frustum;
pub use render_gpu::contracts::film;
pub mod gfx_scene;
pub mod host;
pub mod model_lighting;
pub use render_gpu::contracts::model_lighting_atlas;
pub mod present;
pub mod smodel;
pub mod view_parms;
pub mod world_instances;
pub mod xmodel_draw;

pub use camera::{
    CameraView, CameraWorld, FlyCamera, SimCamera, WorldCameraPose, place_simulation_pose,
    place_simulation_transform, transform_from_iw_view,
};
pub use dpvs_cells::{PublishedCellView, PublishedCellVis, WorldDpvsCells};
pub use dyn_atpoint::DynAtPointLookup;
pub use frustum::{FrustumSpec, clip_from_world_frustum_planes, perspective_frustum_planes};
pub use gfx_scene::{
    AddBModelArgs, AddBModelPose, AddDObjArgs, AddDObjPose, GfxScene, GfxSceneBrush, GfxSceneDobj,
    GfxSceneModel, SCENE_BRUSH_CAP, SCENE_DOBJ_CAP, SCENE_GFX_ENT_CAP, SCENE_INDEX_EMPTY,
    SCENE_MODEL_CAP, SCENE_VIEWMODEL_ENTNUM, SCENE_VIEWMODEL_FX_FLAGS, SCENE_VIEWMODEL_LEFT_ENTNUM,
    SceneAddError, SceneAddKind, SceneEntSkinnedSurfs, pack_scene_info, scene_info_entnum,
};
pub use host::{
    HostGfxScene, SceneEntSkinInput, SceneEntSkinInputs, SceneEntSkinModel, SceneEntSkinPending,
    SceneEntSkinPendingModel, SceneEntSurfaceCache, ScriptMoverBmodelClaim,
    SpotShadowEntityOriginTrack, SpotShadowSceneOccupancy, clear_host_gfx_scene,
    expand_scene_ent_pending, gfx_scene_spot_shadow_dobj_slots, gfx_scene_spot_shadow_model_slots,
    hide_part_bits_from_tags, occupy_add_bmodel, occupy_add_dobj, occupy_add_dobj_fx,
    occupy_script_brushes, scene_quat_from_angles, scene_quat_from_viewmodel_axes,
    snapshot_spot_shadow_occupancy, store_scene_ent_pending,
};
pub use model_lighting::{
    ModelLightingOwner, ModelLightingRequest, ModelLightingRequests, ResolvedModelLighting,
    ResolvedModelLightingTable,
};
pub use present::{TessMaterials, WorldPresentFacts};
pub use render_gpu::contracts::model_lighting_atlas::{
    ModelLightingAtlasTileWrite, ModelLightingAtlasTileWrites, WorldModelLightingAtlas,
    model_lighting_tile_texels,
};
pub use render_gpu::contracts::image_handles::{
    drain_requested_material_images, request_material_image,
};
pub(crate) use smodel::ModelLodPublication;
pub use smodel::{
    AuthoredMaps, FamilyLodView, LodRampArgs, LodRampSkinnedDvar, LodViewKey, LodViewProfiles,
    SmodelPassMaterial, runtime_cull_face, runtime_maps, smodel_camera_lod, smodel_lod_program,
};
pub use view_parms::{
    LockPvsView, PreparedSceneView, RLockPvs, RSubwindowDvar, RZnearDepthhackDvar, RZnearDvar,
    SceneViewProjection, SceneViewTarget, SmEnableDvar, SmSunEnableDvar, host_clip_from_view,
    lens_world_from_parent_child, pack_live_view_parms, prepare_scene_view,
};
pub use world_instances::{
    WorldDynEntEntry, WorldDynEntId, WorldDynEntInstance, WorldDynEntStore, WorldScriptModelEntry,
    WorldScriptModelHandle, WorldScriptModelInstance, WorldScriptModelStore,
};
pub use xmodel_draw::{
    PreparedSunShadowFrame, XModelCasterBound, XModelColourRefusal, XModelSurfaceDraw,
};

#[derive(Default)]
pub struct PortalRenderControls(pub render_gpu::contracts::portal_plan::PortalRenderSettings);

pub use render_gpu::contracts::image_handles;
pub use render_gpu::contracts::image_handles::{
    RuntimeImageHandles, RuntimeImageHandlesData, RuntimeLightmapHandles,
};

pub use render_gpu::resources::texture::TextureHandle;

pub use render_gpu::contracts::FrameViewTarget;

pub use render_gpu::contracts::commands as native_commands;
pub use render_gpu::contracts::commands::{
    NativeCommands, NativeRenderContext, NativeTimingRecorder, NativeTimingResults,
};

pub use render_gpu::contracts::device::{
    NativeAdapter, NativeDevice, NativeGpuHandles, NativeGpuHandles as NativeGpuResources,
    NativeQueue,
};

pub use render_gpu::contracts::native_camera::{
    NativeCamera, NativeSceneCamera, NativeView, ViewKind, prepare_camera_submission,
};

pub use render_gpu::contracts::{NativeTextureView, NativeTextureViews};
mod native_projection;
pub use native_projection::{ProjectionRuntime, publish_projection};

pub mod camera_state;
pub use camera_state::{
    ActiveSceneCamera, MatchSceneCamera, NativeMsaa, OverlayCameraSlot, SceneCameras,
    VIEW_ID_FRONTEND, VIEW_ID_LOADING, VIEW_ID_OVERLAY_UI, VIEW_ID_PRESENT, VIEW_ID_SCENE,
};

use camera_state::ClearColor;
use frame::Tracked;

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
    pub fn set_gpu(&mut self, gpu: &render_gpu::resources::device::GpuRuntime) {
        self.gpu = Some(NativeGpuResources::from_runtime(gpu));
    }

    pub fn device(&self) -> Option<&crate::scene::NativeDevice> {
        self.gpu.as_ref().map(|g| &g.device)
    }

    pub fn queue(&self) -> Option<&crate::scene::NativeQueue> {
        self.gpu.as_ref().map(|g| &g.queue)
    }

    pub fn adapter(&self) -> Option<&crate::scene::NativeAdapter> {
        self.gpu.as_ref().map(|g| &g.adapter)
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
