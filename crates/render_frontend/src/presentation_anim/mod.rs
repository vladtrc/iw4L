pub mod anim;
pub mod draw;
mod draw_build;
pub mod geometry;
pub mod lighting;
pub mod occupancy;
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
    RemotePlayer, SessionViewmodel, capture_film_frame, occupy_fpv_scene, spawn_pending_fpv,
    stamp_fpv_placement_matrix, sync_camera_from_presented, tick_fpv_viewmodel,
};
pub use state::{RenderAnimAssets, RenderAnimState};

pub fn prepare_fpv_and_materials(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    crate::presentation_anim::anim::fpv_prepared::prepare_fpv_compositions(
        PrepareFpvInputs {
            viewer: net.local_presentation(),
            weapons: assets.weapons.map(|t| &**t),
            models: assets.models.map(|t| &**t),
            tess: &scene.tess_materials,
            lighting: scene.model_lighting_atlas.as_ref(),
            load: assets.load,
        },
        &mut anim.prepared_fpv,
    );
    crate::presentation_anim::anim::model_materials::prepare_model_materials(
        assets.models,
        assets.weapons,
        assets.scene_models,
        ModelMaterialAdmission {
            tess: &scene.tess_materials,
            atlas: scene.model_lighting_atlas.as_ref(),
            prepared: &mut anim.prepared_model_materials,
        },
    );
}

use crate::presentation_anim::anim::fpv_prepared::PrepareFpvInputs;
use crate::presentation_anim::anim::model_materials::ModelMaterialAdmission;
