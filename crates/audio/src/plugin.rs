use frame::FrameState;
use net::NetState;

use crate::AudioState;

pub struct AudioPlugin;

impl AudioPlugin {
    pub fn init() -> AudioState {
        AudioState::new()
    }
}

pub fn pre_update_sound_bank(
    frame: &FrameState,
    audio: &mut AudioState,
    load: Option<&assets::LoadRuntime>,
    map_sound: &mut Option<assets::PreparedMatchSound>,
) {
    if !frame.in_loading() {
        return;
    }
    crate::ambient::start_sound_bank_compose(frame, audio, load);
    crate::ambient::install_sound_bank(frame, audio, load, map_sound);
}

#[allow(clippy::too_many_arguments)]
pub fn pre_update_match_audio(
    frame: &FrameState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
    type10: Option<&assets::MatchType10SoundHints>,
    catalog: Option<&assets::FrontendContent>,
    teams: Option<&assets::SessionPresentation>,
    load: Option<&assets::LoadRuntime>,
) {
    if !frame.in_match() {
        return;
    }
    crate::entity_events::bind_notetrack_sounds(audio, weapons);
    crate::match_set::run_match_clips(frame, audio, weapons, type10, catalog, teams, load);
}

pub fn update_predict_audio(frame: &FrameState, net: &NetState, audio: &mut AudioState) {
    crate::backend::publish_audio_context(frame, net, audio);
    if frame.in_match() {
        crate::playback::play_weapon_sound_messages(audio);
    }
}

pub fn update_eq(frame: &FrameState, net: &NetState, audio: &mut AudioState) {
    if !frame.in_match() {
        return;
    }
    crate::eq::update_eq(frame, net, audio);
}

pub fn update_effects(
    frame: &mut FrameState,
    net: &mut NetState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
    loading: Option<&assets::LoadingScreen>,
) {
    crate::frontend::run_ui_audio(frame, audio);
    if !frame.in_match() {
        return;
    }
    if frame.in_live_timeline() {
        crate::script_sounds::update(frame, net, audio, loading);
    }
    crate::master::update(frame, net, audio);
    crate::script_mix::update_channel_mix(net, audio);
    crate::time_scale::update(frame, net, audio);
    crate::room_mix::update_room_mix(frame, net, audio);
    crate::playback::run_playback_effects(frame, net, audio, weapons, loading);
}

pub fn on_centity_retired(audio: &mut AudioState, event: net::CEntityRetired) {
    let emitter = u32::from(event.number);
    if let Some(runtime) = audio.runtime.as_ref() {
        runtime.stop_emitter_loops(emitter);
        audio.projectile_loops.remove(event.id, runtime);
        audio.flame_streams.remove(event.id, runtime);
        audio.destructible_sources.retire_emitter(emitter, runtime);
    }
}

pub fn on_entity_event_sound(
    net: &NetState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
    event: net::EntityEventSound,
) {
    crate::entity_events::entity_event_sound(net, audio, weapons, event);
}

pub fn on_entity_movement_sound(
    net: &NetState,
    audio: &mut AudioState,
    event: net::EntityMovementSound,
) {
    crate::entity_events::movement_sound(net, audio, event);
}

pub fn on_entity_grenade_contact(
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
    event: net::EntityGrenadeContact,
) {
    crate::entity_events::grenade_contact(audio, weapons, event);
}

pub fn on_entity_rumble(net: &NetState, audio: &mut AudioState, event: net::EntityRumble) {
    crate::rumble::script_rumble(net, audio, event);
}
