pub mod anim;
pub mod draw;
mod draw_build;
pub mod geometry;
pub mod lighting;
pub mod occupancy;
mod plugin;
mod state;

/// Associates a screenshot with the exact geometry and projection submitted for that film frame.
#[derive(Clone, Copy, Debug)]
pub struct FilmOutputFrame {
    pub number: u64,
    pub fps: u32,
}

#[derive(Default)]
pub struct PendingFilmOutputFrame(pub Option<FilmOutputFrame>);

pub use anim::dobj_pose::{
    HostDObjPoseFrame, PosedPlayer, PosedPlayerFrame, PosedPlayerHead, ScriptModelBoltDemand,
    ScriptModelDObjFrame,
};
pub use anim::fpv_host::{
    FpvBoltTargets, FpvHeldLife, FpvHeldSettled, FpvPoseGenerator, FpvPoseKind, FpvPoseProduct,
    FpvPosedFrame, FpvPresentCursor, PendingFpvNotetracks, PendingFpvSpawn, PendingFpvSpawnRequest,
};
pub use anim::fpv_prepared::{
    FpvRigSet, FpvWeaponSlot, FpvWeaponTable, FpvWeaponView, PreparedFpv, prepare_fpv_compositions,
};
pub use anim::model_materials::{PreparedModelMaterials, prepare_model_materials};
pub use anim::viewmodel_controller::{
    AdvanceResult, EventResult, ViewmodelController, ViewmodelEvent, WeaponState,
};
pub use anim::*;
pub use draw::*;
pub use draw_build::*;
pub use lighting::{
    fpv_dobj_lighting_box_half, fpv_dobj_skel_radii, lighting_box_half,
    script_model_lighting_box_half, viewmodel_lighting_origin,
};
pub use occupancy::remote_body::on_centity_retired;
pub use occupancy::{
    DynEntCellBits, DynEntPhysClip, DynEntPhysWorld, FpvPlacementRoot, GunOffset,
    MissileEffectsStore, PendingViewHurt, RemoteBodies, RemoteBodyEntry, RemoteFxBolts,
    RemotePlayer, RenderFocus, SessionViewmodel, capture_film_frame, occupy_fpv_scene,
    spawn_pending_fpv, stamp_fpv_placement_matrix, sync_camera_from_presented, tick_fpv_viewmodel,
};
pub use plugin::{
    pre_update_reset_remote_kits, update_begin_remote_body_tess, update_dyn_ent_draw,
    update_dyn_ent_phys, update_enqueue_remote_body_lighting, update_fpv_dobj_pose,
    update_fpv_spawn_tick_place, update_fpv_stamp_and_skin, update_occupy_fpv_and_remote,
    update_occupy_missiles_and_items, update_pose_bodies_items_missiles, update_pose_script_models,
    update_prepare_fpv_and_materials, update_publish_missile_poses, update_submit_remote_bodies,
    update_sync_and_occupy_remote_and_script_models, update_sync_camera_from_presented,
    update_sync_fpv_held_weapon, update_sync_fpv_status_to_probe,
    update_view_kick_and_screen_effects,
};
pub use state::{RenderAnimAssets, RenderAnimState};
