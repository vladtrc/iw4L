pub mod dyn_ent;
pub mod dyn_ent_phys;
mod film_capture;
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
    FpvGeometrySet, FpvPlacementRoot, FpvPlacementSet, SessionViewmodel, occupy_fpv_scene,
    spawn_pending_fpv, stamp_fpv_placement_matrix, tick_fpv_viewmodel,
};
pub use remote_body::{RemoteFxBolts, RemotePlayer};
pub use script_model::{RenderFocus, ScriptModelDrawSet, ScriptModelSkinSet};
pub use view_kick::{GunOffset, PendingViewHurt, sync_camera_from_presented};

/// Schedule adapter retained until film capture's scene queries have native owners.
pub fn capture_film_frame(world: &mut bevy_ecs::world::World) {
    if std::env::var_os("IW4L_FILM_CAPTURE").is_some() {
        world.run_system_cached(film_capture::capture).expect("film capture");
    }
}
