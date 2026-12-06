mod scene_value;
pub use scene_value::SceneValue;
mod prepare_status;
pub use prepare_status::{SkinFailure, WorldPresentAck};
mod skin_support;
pub use skin_support::SkinSupport;
pub mod camera;
pub mod dpvs_cells;
pub mod dyn_atpoint;
pub mod film;
pub use frame::frustum;
pub mod gfx_scene;
pub mod host;
pub mod model_lighting;
pub mod model_lighting_atlas;
mod plugin;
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
pub use model_lighting_atlas::{
    ModelLightingAtlasTileWrite, ModelLightingAtlasTileWrites, WorldModelLightingAtlas,
    model_lighting_tile_texels,
};
pub use plugin::RenderSceneState;
pub use present::{TessMaterials, WorldPresentFacts};
pub use smodel::{
    AuthoredMaps, FamilyLodView, LodRampArgs, LodRampSkinnedDvar, LodViewKey, LodViewProfiles,
    SmodelPassMaterial, runtime_cull_face, runtime_maps, smodel_camera_lod,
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
pub struct PortalRenderControls(pub render_frame::portal_plan::PortalRenderSettings);

/// Transitional renderer-owned image handle publication.
pub mod image_handles;

pub use gpu_core::texture::TextureHandle;

pub use render_contracts::FrameViewTarget;

mod native_commands;
pub use native_commands::{
    NativeCommands, NativeRenderContext, NativeTimingRecorder, NativeTimingResults,
};

mod native_gpu;
pub use native_gpu::{
    NativeAdapter, NativeAdapterInfo, NativeDevice, NativeDeviceValue, NativeGpuResources,
    NativeQueue,
};


pub use render_contracts::native_camera::{
    NativeCamera, NativeSceneCamera,
    NativeView, ViewKind, prepare_camera_submission,
};

pub use render_contracts::NativeTextureView;
pub type NativeTextureViews = SceneValue<render_contracts::NativeTextureViews>;
mod native_projection;
pub use native_projection::{ProjectionRuntime, publish_projection};

pub mod camera_state;
pub use camera_state::{
    ActiveSceneCamera, MatchSceneCamera, NativeMsaa, OverlayCameraSlot, SceneCameras,
    VIEW_ID_FRONTEND, VIEW_ID_LOADING, VIEW_ID_OVERLAY_UI, VIEW_ID_PRESENT, VIEW_ID_SCENE,
};
pub use render_contracts::device::NativeGpuHandles;
