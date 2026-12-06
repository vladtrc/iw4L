mod aliases;
mod ambient;
mod attenuation;
mod backend;
mod breath;
mod clip_store;
mod decode_budget;
mod entity_events;
mod frontend;
mod media_queue;
mod messages;
mod pcm;
mod pcm_budget;
mod pcm_stream;
mod playback;
mod rumble;
mod shellshock;
mod space;
mod start;
mod state;
mod weapon_sounds;
pub use state::AudioState;

pub use aliases::{
    StepGait, footstep_aliases, gear_alias, gear_rattle_alias, land_aliases, quiet_surface_alias,
    select_cg_fire_alias, select_fire_alias, step_prefix, surface_alias_candidates,
    world_surface_alias,
};
pub use ambient::{MapAmbientBooted, SoundIwd};
pub use clip_store::{ClipPath, ClipPathCost, ClipPrepCost, ClipStore, clip_prep_cost};
pub use frontend::{FrontendAudio, FrontendAudioRuntime};
pub use match_set::{AudioReady, AudioSilent};
pub use messages::{
    AliasCommand, BoundWeaponSound, FlameFire, Footstep, LandSound, PlayAlias, SND_ENT_LOCAL,
    SurfaceSound, ViewmodelNotetrack, ViewmodelNotetracks, WeaponSound, ent_from_number,
};
pub use playback::{MissingAliasGaps, SoundBank, world_oneshot_channel_gains, world_oneshot_pan};
pub use space::{distance_inches, transform_inches};
pub use start::{
    SoundClass, StartDecision, StartDecisions, StartFailure, StartOutcome, SuppressReason,
};

mod destructible_loops;
mod flame_loops;
mod match_set;
mod match_voices;
mod projectile_loops;

mod weapon_lock {
    pub(crate) const ALIASES: [&str; 2] = ["javelin_clu_aquiring_lock", "javelin_clu_lock"];
}

mod eq;
mod master;
mod room_dsp;
mod room_mix;
mod script_ambient;
mod script_mix;
mod script_music;
mod script_sounds;
mod time_scale;

mod admission;
mod control;
mod cue;
mod pending;
pub use cue::CueFailure;
mod device;
mod diagnostics;
pub use diagnostics::{emit as emit_audio_diagnostic, enabled as audio_diagnostics_enabled};
mod render_core;
mod runtime;
mod sources;
pub use admission::AdmissionFailure;
pub use backend::{AudioSubmissionRuntime, shutdown_runtime};
pub use render_core::InstanceStatus;
pub use runtime::{AudioDiagnostics, AudioRuntime, AudioWorker};

mod media;
mod mix_bus;

pub use decode_budget::{DecodeMemory, decode_memory};
pub use media::PcmError;
pub use pcm_budget::{PcmMemory, pcm_memory};
pub use pcm_stream::{PcmClock, PcmStream};
pub use render_core::{QUANTUM, SAMPLE_RATE};

mod spatial;

mod cue_execution;
mod event;
pub use event::{AnimationMarkerId, AudioEvent, AudioEventId, AudioOccurrence};

pub use ambient::{
    CreateFxOneshotEmitters, LoadingAudio, LoadingAudioStatus, PreparedMatchAudio,
    SessionMapScriptSound,
};

mod portal_space;

use frame::FrameState;
use net::NetState;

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
        frame.test_controller_rumble.clear();
        net.svc_local_sounds.clear();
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
