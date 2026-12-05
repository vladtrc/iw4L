use crate::aliases::namespace_alias;
use crate::cue::CueHandle;
use crate::cue_execution::CueTrigger;
use crate::playback::TrackedCuePlayback;
use crate::{SoundBank, SoundClass};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::ScopeApp;

#[derive(Resource, Default)]
pub(crate) struct ScriptMusicPlayback {
    pending: Option<String>,
    active: Option<CueHandle>,
}

pub(crate) fn update_script_music(
    ready: Res<crate::AudioReady>,
    mut cues: TrackedCuePlayback,
    loading: Option<Res<frame::FrameValue<assets::LoadingScreen>>>,
    mut events: MessageReader<net::SvcScriptAudio>,
    bank: Option<Res<SoundBank>>,
    mut playback: ResMut<ScriptMusicPlayback>,
    mut mix: ResMut<crate::script_mix::ScriptAudioMix>,
) {
    if playback
        .active
        .as_ref()
        .is_some_and(|handle| !handle.active())
    {
        playback.active = None;
    }
    for event in events.read() {
        match &event.0 {
            sim::ScriptAudioCommand::TimeScaleFactor { .. }
            | sim::ScriptAudioCommand::ResetTimeScale
            | sim::ScriptAudioCommand::EntitySound { .. }
            | sim::ScriptAudioCommand::EqBands { .. }
            | sim::ScriptAudioCommand::Eq { .. }
            | sim::ScriptAudioCommand::DeactivateEq { .. }
            | sim::ScriptAudioCommand::EqLerp { .. }
            | sim::ScriptAudioCommand::Reverb { .. }
            | sim::ScriptAudioCommand::DeactivateReverb { .. }
            | sim::ScriptAudioCommand::ChannelVolumes { .. }
            | sim::ScriptAudioCommand::DeactivateChannelVolumes { .. } => {}
            sim::ScriptAudioCommand::MusicPlay(alias) => {
                if playback.pending.is_some() || playback.active.is_some() {
                    diag::warn!(
                        Audio,
                        "audio: music transport is busy; alias {alias} was not started"
                    );
                    continue;
                }
                playback.pending = Some(alias.clone());
            }
            sim::ScriptAudioCommand::SoundFade { volume, fade_ms } => {
                mix.fade(cues.audio_frame(), *volume, *fade_ms);
            }
            sim::ScriptAudioCommand::MusicStop { fade_ms } => {
                playback.pending = None;
                if let Some(handle) = &playback.active {
                    handle.release(
                        cues.audio_frame(),
                        (*fade_ms).max(0) as u64 * u64::from(crate::render_core::SAMPLE_RATE)
                            / 1000,
                    );
                }
                if *fade_ms <= 0 {
                    playback.active = None;
                }
            }
        }
    }
    if !ready.0.is_ready() || loading.is_some_and(|screen| !screen.is_complete()) {
        return;
    }
    let Some(bank) = bank else { return };
    let Some(alias) = playback.pending.take() else {
        return;
    };
    let (namespace, name) = namespace_alias(&alias);
    let handle = cues.trigger(CueTrigger {
        force_master: false,
        event: None,
        bank: bank.0.clone(),
        namespace,
        alias: name.into(),
        bound: None,
        origin_inches: None,
        emitter: None,
        class: SoundClass::Music,
        pitch_scale: 1.0,
        volume_scale: 1.0,
        fallbacks: Vec::new(),
    });
    playback.active = Some(handle);
}

pub(crate) fn register(app: &mut App) {
    app.scoped::<ScriptMusicPlayback>(frame::MatchScope::Live)
        .add_systems(
            Update,
            update_script_music
                .in_set(frame::InMatch)
                .in_set(net::ClientSet::Effects),
        );
}
