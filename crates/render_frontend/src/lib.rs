extern crate self as render_frontend;

pub mod adapters;
pub mod assemble;
pub mod prepare;
pub mod schedule;
pub mod state;

pub use state::{RenderFrontendAssets, RenderFrontendState};

pub use assemble::drawsurf::*;
pub use assemble::{
    HOST_XMODEL_RIGID_TESS_INFO_PACKED_ARM, PackDraw, PackKind, pack_spot_shadow_frontend,
    pack_sun_shadow_frontend,
};
pub use prepare::scene::world::*;
pub use prepare::sun::{add_bsp_sun_shadow_partition};
pub use prepare::worker_cmds::{
    AddWorkerCmd, CELL_VISIT_FIRST, CELL_VISIT_FRUSTUM, CellFrustumWorkerCmd, DpvsEntWorkerCmd,
    SkinCachedStaticModelCmd, WORKER_CMD_CELL_DYN_BRUSH, WORKER_CMD_CELL_DYN_MODEL,
    WORKER_CMD_CELL_SCENE_ENT, WORKER_CMD_COUNT, WORKER_CMD_DPVS_ENT, WORKER_CMD_SMODELCACHE,
    WorkerCmdBusyInput, WorkerCmdError, WorkerCmdQueues, enqueue_cell_frustum_cmds,
};
pub use prepare::{
    AddBModelArgs, AddBModelPose, AddDObjArgs, AddDObjPose, GfxScene, GfxSceneBrush, GfxSceneDobj,
    GfxSceneModel, SCENE_BRUSH_CAP, SCENE_DOBJ_CAP, SCENE_GFX_ENT_CAP, SCENE_INDEX_EMPTY,
    SCENE_MODEL_CAP, SCENE_VIEWMODEL_ENTNUM, SCENE_VIEWMODEL_FX_FLAGS, SCENE_VIEWMODEL_LEFT_ENTNUM,
    SceneAddError, SceneAddKind, SceneEntSkinnedSurfs, pack_scene_info, scene_info_entnum,
};
