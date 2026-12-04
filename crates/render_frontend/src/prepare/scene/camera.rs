pub use render_scene::{FlyCamera, FpvLens, SimCamera, WorldCameraPose, transform_from_iw_view};

use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_time::prelude::*;
use bevy_transform::prelude::*;
use frame::input::{InputFrame, KeyCode};

pub(crate) fn fly_camera(
    time: Res<Time>,
    input: Res<InputFrame>,
    sim_cam: Option<Res<SimCamera>>,
    level: Option<Res<net::ClientLevel>>,
    mut q: Query<(
        &mut Transform,
        &mut FlyCamera,
        &mut render_scene::CameraWorld,
    )>,
) {
    let (sim_driven, freeze_fly) = sim_cam
        .as_ref()
        .map(|c| (c.enabled, c.freeze_fly))
        .unwrap_or((false, false));
    if sim_driven || freeze_fly {
        return;
    }
    // A portal-atlas point names its slab; a shared-scene point does not.
    let slab_owned = !matches!(
        level
            .as_deref()
            .and_then(|level| level.content.atlas())
            .map(|atlas| &atlas.space),
        Some(asset_core::world_frame::SceneSpace::Shared(_))
    );
    let dt = time.delta_secs();
    for (mut transform, mut cam, mut camera_world) in &mut q {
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
            continue;
        }

        let mut movement = Vec3::ZERO;
        let forward = {
            let f = *transform.forward();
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
    }
}
