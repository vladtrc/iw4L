use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use net::FrameClock;
use render_frame::{SunEffectsFrame, angular_lerp};
use render_scene::camera_state::Camera3d;

use super::command_context::MapSunEffects;
use crate::prepare::scene::camera::FpvLens;
use crate::prepare::scene::view_parms::PreparedSceneView;

#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct SunEffectsFrameInput {
    pub frame: Option<SunEffectsFrame>,
}

#[derive(Resource, Default)]
pub(crate) struct SunEffectsCameraTrack {
    camera_key: u64,
    origin: Vec3,
    armed: bool,
}

const CAMERA_CUT_ORIGIN: f32 = 512.0;

#[expect(
    clippy::type_complexity,
    reason = "Bevy system parameters keep scheduler resource access explicit."
)]
pub(crate) fn publish_sun_effects_frame(
    mut published: ResMut<SunEffectsFrameInput>,
    mut track: ResMut<SunEffectsCameraTrack>,
    sun: Option<Res<MapSunEffects>>,
    prepared: Option<Res<PreparedSceneView>>,
    clock: Option<Res<FrameClock>>,
    cameras: Query<(Entity, &GlobalTransform), (With<Camera3d>, Without<FpvLens>)>,
) {
    let Some(def) = sun.and_then(|sun| sun.def) else {
        *published = SunEffectsFrameInput::default();
        *track = SunEffectsCameraTrack::default();
        return;
    };
    let Some(view) = prepared.filter(|view| view.ready) else {
        *published = SunEffectsFrameInput::default();
        return;
    };
    let (camera_key, origin) = cameras
        .iter()
        .next()
        .map(|(entity, transform)| (entity.to_bits(), transform.translation()))
        .unwrap_or((0, view.eye));
    let origin_delta = if track.armed {
        origin.distance(track.origin)
    } else {
        0.0
    };
    let camera_cut =
        !track.armed || track.camera_key != camera_key || origin_delta > CAMERA_CUT_ORIGIN;
    track.camera_key = camera_key;
    track.origin = origin;
    track.armed = true;

    let direction = Vec3::from_array(def.direction);
    let view_dot = direction.dot(view.forward);
    let clip = view.clip_from_world * direction.extend(0.0);
    let behind_camera = !(clip.w.is_finite() && clip.w > 0.0);
    let flare_lerp = angular_lerp(view_dot, def.flare_min_dot, def.flare_max_dot);
    let blind_lerp = if def.blind_max_darken > 0.0 {
        angular_lerp(view_dot, def.blind_min_dot, def.blind_max_dot)
    } else {
        0.0
    };
    let glare_lerp = if def.glare_max_lighten > 0.0 {
        angular_lerp(view_dot, def.glare_min_dot, def.glare_max_dot)
    } else {
        0.0
    };
    let dt_ms = clock
        .map(|clock| clock.frametime())
        .filter(|dt| *dt > 0)
        .unwrap_or(10);
    published.frame = Some(SunEffectsFrame {
        camera_key,
        camera_cut,
        dt_ms,
        view_dot,
        clip: clip.to_array(),
        viewport_w: view.rt_w.max(1) as f32,
        viewport_h: view.rt_h.max(1) as f32,
        sprite_size: def.sprite_size.max(0.0),
        flare_size: def.flare_min_size + flare_lerp * def.flare_max_size,
        flare_alpha: (flare_lerp * def.flare_max_alpha).clamp(0.0, 1.0),
        flare_fade_in_ms: def.flare_fade_in_ms.max(0),
        flare_fade_out_ms: def.flare_fade_out_ms.max(0),
        blind_goal: (blind_lerp * def.blind_max_darken).clamp(0.0, 1.0),
        blind_fade_in_ms: def.blind_fade_in_ms.max(0),
        blind_fade_out_ms: def.blind_fade_out_ms.max(0),
        glare_goal: (glare_lerp * def.glare_max_lighten).clamp(0.0, 1.0),
        glare_fade_in_ms: def.glare_fade_in_ms.max(0),
        glare_fade_out_ms: def.glare_fade_out_ms.max(0),
        behind_camera,
    });
}
