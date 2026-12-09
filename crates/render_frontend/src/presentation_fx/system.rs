use crate::scene::ActiveSceneCamera;
use fx::{FxMsec, set_presentation_clock};
use net::GameActive;

use crate::presentation_fx::{FxCameraOrigin, RenderFxState};

pub fn pre_update_clear_vehicle_fx(frame: &frame::FrameState, fx: &mut RenderFxState) {
    if !frame.in_match() {
        return;
    }
    fx.presented_vehicle_fx.by_id.clear();
}

pub fn update_latch_cgame_active(
    frame: &frame::FrameState,
    scene: &crate::scene::RenderSceneState,
    net: &mut net::NetState,
) {
    if !frame.in_match() {
        return;
    }
    let spawned = scene.world_present_facts.spawned;
    let has_snap = net.last_adopted.next().is_some();
    net.game_active.0 = GameActive::from_first_snapshot(spawned, has_snap);
}

pub fn update_stamp_presentation_clock(
    frame: &frame::FrameState,
    net: &net::NetState,
    fx: &mut RenderFxState,
) {
    if !frame.in_match() {
        return;
    }
    let msec = FxMsec(net.frame_clock.time());
    set_presentation_clock(&mut fx.host_fx_system.0, msec);
}

pub fn update_stamp_fx_camera_origin(
    frame: &frame::FrameState,
    scene: &crate::scene::RenderSceneState,
    fx: &mut RenderFxState,
) {
    if !frame.in_match() {
        return;
    }
    stamp_fx_camera_origin(&scene.active_camera, &mut fx.camera_origin);
}

pub fn update_fx_effects(
    frame: &frame::FrameState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    fx: &mut RenderFxState,
) {
    if !frame.in_match() {
        return;
    }
    report_particle_resolution(net, fx);
    play_pending_fx_sounds(net, audio, fx);
}

pub fn stamp_fx_camera_origin(cameras: &ActiveSceneCamera, origin: &mut FxCameraOrigin) {
    origin.0 = cameras
        .host_pose()
        .map(|transform| transform.translation.to_array())
        .unwrap_or([0.0; 3]);
}

fn play_pending_fx_sounds(
    net: &net::NetState,
    audio: &mut audio::AudioState,
    fx: &mut RenderFxState,
) {
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        return;
    };
    let clock = &net.frame_clock;
    let batch = std::mem::take(&mut fx.host_fx_system.0.pending_sounds);
    for req in batch {
        if req.msec_begin < clock.old_time() {
            continue;
        }
        match crate::presentation_fx::present::catalog_lookup(&catalog.0, req.catalog_index)
            .and_then(|parent| parent.elems.get(req.def_index as usize))
            .map(|elem| elem.sound_in_bank(req.random_seed, &bank.0))
        {
            None | Some(asset_game::FxBankSound::Gap) => {
                diag::warn_once!(
                    World,
                    "elem {def_index} is Sound and its Bound alias could not play",
                    def_index = req.def_index
                );
            }
            Some(asset_game::FxBankSound::Silent) => {}
            Some(asset_game::FxBankSound::Play { namespace, alias }) => {
                audio
                    .alias_commands
                    .push(audio::AliasCommand::Play(audio::PlayAlias {
                        event: None,
                        namespace,
                        alias: alias.to_owned(),
                        fallback: None,
                        origin_inches: Some(req.origin),
                        snd_ent: Some(fx_iw4::FX_ENTITYNUM_WORLD),
                    }));
            }
        }
    }
}

fn report_particle_resolution(net: &net::NetState, fx: &mut RenderFxState) {
    let requested = net
        .last_adopted
        .snap
        .as_deref()
        .is_some_and(|snapshot| snapshot.meta.objectives.half_res_particles);
    if fx.last_half_res_particles != Some(requested) {
        fx.last_half_res_particles = Some(requested);
        if requested {
            diag::warn!(
                World,
                "particle resolution: half-resolution requested; current renderer uses full scene resolution"
            );
        }
    }
}
