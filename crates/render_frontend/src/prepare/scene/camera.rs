pub use render_scene::{
    ActiveSceneCamera, FlyCamera, SimCamera, WorldCameraPose, transform_from_iw_view,
};

use glam::prelude::*;
use frame::input::KeyCode;

pub fn fly_camera(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    scene: &mut render_scene::RenderSceneState,
) {
    let time = &frame.time;
    let input = &frame.input_frame;
    let sim_cam = &scene.sim_camera;
    let level = &net.client_level;
    let scene_cam = &mut scene.active_camera;
    let listener = &mut frame.audio_listener_pose;
    let (sim_driven, freeze_fly) = (sim_cam.enabled, sim_cam.freeze_fly);
    if sim_driven || freeze_fly {
        return;
    }
    // A portal-atlas point names its slab; a shared-scene point does not.
    let slab_owned = !matches!(
        level
            .content
            .atlas()
            .map(|atlas| &atlas.space),
        Some(asset_core::world_frame::SceneSpace::Shared(_))
    );
    let dt = time.delta_secs();
    if let Some(entry) = scene_cam.get_mut() {
        let transform = &mut entry.host_pose;
        let cam = &mut entry.fly;
        let camera_world = &mut entry.world;
        let look = 1.6 * dt;
        let mut yaw_delta = 0.0;
        let mut pitch_delta = 0.0;
        if input.keys.pressed(KeyCode::ArrowLeft) {
            yaw_delta += look;
        }
        if input.keys.pressed(KeyCode::ArrowRight) {
            yaw_delta -= look;
        }
        if input.keys.pressed(KeyCode::ArrowUp) {
            pitch_delta += look;
        }
        if input.keys.pressed(KeyCode::ArrowDown) {
            pitch_delta -= look;
        }
        let new_pitch = (cam.pitch + pitch_delta).clamp(-1.54, 1.54);
        pitch_delta = new_pitch - cam.pitch;
        cam.yaw += yaw_delta;
        cam.pitch = new_pitch;

        if yaw_delta != 0.0 {
            transform.rotate_z(yaw_delta);
        }
        if pitch_delta != 0.0 {
            transform.rotate_local_x(pitch_delta);
        }

        if sim_driven {
            return;
        }

        let mut movement = Vec3::ZERO;
        let forward = {
            let f = transform.forward();
            let flat = Vec3::new(f.x, f.y, 0.0);
            if flat.length_squared() > 1e-6 {
                flat.normalize()
            } else {
                Vec3::Y
            }
        };
        let right = Vec3::new(forward.y, -forward.x, 0.0);
        if input.keys.pressed(KeyCode::KeyW) {
            movement += forward;
        }
        if input.keys.pressed(KeyCode::KeyS) {
            movement -= forward;
        }
        if input.keys.pressed(KeyCode::KeyD) {
            movement += right;
        }
        if input.keys.pressed(KeyCode::KeyA) {
            movement -= right;
        }
        if input.keys.pressed(KeyCode::KeyE) {
            movement += Vec3::Z;
        }
        if input.keys.pressed(KeyCode::KeyQ) {
            movement -= Vec3::Z;
        }

        if movement != Vec3::ZERO {
            let sprint = if input.keys.pressed(KeyCode::ShiftLeft) {
                6.0
            } else {
                1.0
            };
            transform.translation += movement.normalize() * cam.speed * sprint * dt;
        }
        if slab_owned {
            camera_world.0 = asset_core::atlas::WorldLayout
                .world_at(transform.translation.to_array())
                .index();
        }
        entry.recompute_world_pose();
        listener.0 = Some(entry.host_pose);
    }
}
