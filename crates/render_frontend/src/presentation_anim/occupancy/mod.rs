pub mod dyn_ent;
pub mod dyn_ent_phys;
#[cfg(feature = "film-capture")]
pub(crate) mod film_capture;
pub mod fpv_present;
pub mod held_sync;
pub mod item;
pub mod killcam;
pub mod missile;
pub mod remote_body;
mod screen_effects;
pub mod script_model;
pub mod third_person;
pub mod view_kick;

pub use dyn_ent::DynEntCellBits;
pub use dyn_ent_phys::{DynEntPhysClip, DynEntPhysWorld};
pub use fpv_present::{
    FpvPlacementRoot, SessionViewmodel, occupy_fpv_scene, spawn_pending_fpv,
    stamp_fpv_placement_matrix, tick_fpv_viewmodel,
};
pub use missile::MissileEffectsStore;
pub use remote_body::{RemoteBodies, RemoteBodyEntry, RemoteFxBolts, RemotePlayer};
pub use view_kick::{GunOffset, PendingViewHurt, sync_camera_from_presented};

#[cfg(feature = "film-capture")]
pub fn capture_film_frame(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
) {
    if std::env::var_os("IW4L_FILM_CAPTURE").is_some() {
        film_capture::capture(scene, net, anim);
    }
}

#[cfg(not(feature = "film-capture"))]
pub fn capture_film_frame(
    _scene: &crate::scene::RenderSceneState,
    _net: &net::NetState,
    _anim: &mut crate::presentation_anim::RenderAnimState,
) {
}
