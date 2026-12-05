use std::sync::Arc;

use asset_audio::SoundCatalog;
use asset_core::FamilyId;
use frame::FrameState;
use glam::prelude::*;
use net::NetState;

use crate::AudioState;
use crate::clip_store::CueFeedback;
use crate::cue::CueHandle;
use crate::cue_execution::CueTrigger;
use crate::messages::{AliasCommand, PlayAlias, SND_ENT_LOCAL, SurfaceSound};
use crate::runtime::AudioRuntime;
use crate::start::{SoundClass, StartDecision, StartDecisions, StartFailure, StartOutcome};

#[derive(Clone)]
pub struct SoundBank(pub Arc<SoundCatalog>);

pub(crate) fn trigger_tracked_cue(
    runtime: &AudioRuntime,
    feedback: &mut CueFeedback,
    request: CueTrigger,
) -> CueHandle {
    let handle = runtime.trigger_cue(request);
    feedback.push(CueHandle(handle.0.clone()));
    handle
}

pub(crate) fn trigger_tracked_faded_cue(
    runtime: &AudioRuntime,
    feedback: &mut CueFeedback,
    request: CueTrigger,
    frames: u64,
) -> CueHandle {
    let handle = runtime.trigger_faded_cue(request, frames);
    feedback.push(CueHandle(handle.0.clone()));
    handle
}

#[derive(Default, Debug)]
pub struct MissingAliasGaps {
    pub aliases: Vec<String>,
}

impl MissingAliasGaps {
    pub fn record(&mut self, alias: &str) {
        if !self.aliases.iter().any(|a| a == alias) {
            diag::warn!(Audio, "audio: missing alias `{alias}` (typed gap)");
            self.aliases.push(alias.to_owned());
        }
    }

    pub fn len(&self) -> usize {
        self.aliases.len()
    }

    pub fn is_empty(&self) -> bool {
        self.aliases.is_empty()
    }
}

pub(crate) fn run_playback_effects(
    frame: &mut FrameState,
    net: &NetState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
    loading: Option<&assets::LoadingScreen>,
) {
    crate::ambient::boot_map_ambient_once(frame, net, audio, loading);
    if frame.role.runs_client() {
        apply_svc_local_sound(net, audio);
    }
    crate::shellshock::update_shellshock_tinnitus(frame, net, audio);
    crate::breath::update(frame, net, audio, weapons);
    play_alias_messages(net, audio);
    collect_cue_decisions(audio);
    play_footstep_messages(audio);
    crate::entity_events::play_viewmodel_notetrack_messages(net, audio, weapons);
    play_bound_weapon_sounds(net, audio);
    crate::rumble::update(frame, net, audio);
    crate::destructible_loops::update(net, audio);
    crate::projectile_loops::update(net, audio, weapons);
    crate::flame_loops::update(frame, net, audio, weapons);
    play_land_sound_messages(audio);
    crate::script_music::update_script_music(net, audio, loading);
    crate::script_ambient::update_script_ambient(net, audio, loading);
}

fn apply_svc_local_sound(net: &NetState, audio: &mut AudioState) {
    for cmd in net.svc_local_sounds.read(&mut audio.svc_local_sound_cursor) {
        let Some((namespace, alias, music)) = net
            .last_adopted
            .sound_alias_name(cmd.index)
            .map(|alias| {
                (
                    audio.announcer_routes.route(alias),
                    audio.announcer_routes.is_music(alias),
                )
            })
            .map(|((namespace, alias), music)| (namespace, alias.to_owned(), music))
        else {
            diag::warn!(
                Audio,
                "audio: svc local sound CS index {} is unresolved (typed gap)",
                cmd.index
            );
            continue;
        };
        if crate::diagnostics::enabled() {
            crate::diagnostics::emit(format!(
                "audio diag: authority_local_sound alias={alias} stop={} index={} server_tick={:?}",
                cmd.stop,
                cmd.index,
                net.last_adopted.next().map(|snapshot| snapshot.tick.0)
            ));
        }
        if cmd.stop {
            audio.alias_commands.write(AliasCommand::Stop {
                namespace,
                alias,
                snd_ent: Some(SND_ENT_LOCAL),
            });
        } else {
            let sound = PlayAlias {
                event: None,
                namespace,
                alias,
                fallback: None,
                origin_inches: None,
                snd_ent: Some(SND_ENT_LOCAL),
            };
            audio.alias_commands.write(if music {
                AliasCommand::PlayMusic(sound)
            } else {
                AliasCommand::Play(sound)
            });
        }
    }
}

fn sound_entity(number: Option<u32>, local: sim::ClientId) -> Option<u32> {
    number.map(|number| {
        if number == SND_ENT_LOCAL {
            local.0
        } else {
            number
        }
    })
}

fn play_alias_messages(net: &NetState, audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let local = net.local_present_client.0;
    for command in audio.alias_commands.read(&mut audio.alias_cursor) {
        let (event, pitch_scale, class) = match command {
            AliasCommand::StopEntityChannel { snd_ent, channel } => {
                runtime.stop_emitter_channel(*snd_ent, *channel);
                continue;
            }
            AliasCommand::StopEntity { snd_ent } => {
                runtime.stop_emitter_cues(*snd_ent);
                continue;
            }
            AliasCommand::Play(event) | AliasCommand::PlayAsMaster(event) => {
                (event, 1.0, SoundClass::World)
            }
            AliasCommand::PlayMusic(event) => (event, 1.0, SoundClass::Music),
            AliasCommand::PlayPitched { sound, pitch } => (sound, *pitch, SoundClass::World),
            AliasCommand::Stop {
                namespace,
                alias,
                snd_ent,
            } => {
                let snd_ent = sound_entity(*snd_ent, local);
                runtime.stop_cue(*namespace, alias, snd_ent);
                continue;
            }
        };
        let Some(bank) = audio.sound_bank.as_ref() else {
            drop_without_bank(
                std::iter::once((event.alias.as_str(), event.event)),
                &mut audio.start_decisions,
            );
            continue;
        };
        play_oneshot_recorded(
            runtime,
            &mut audio.cue_feedback,
            &mut audio.start_decisions,
            crate::cue_execution::CueTrigger {
                force_master: matches!(command, AliasCommand::PlayAsMaster(_)),
                event: event.event,
                bank: Arc::clone(&bank.0),
                namespace: event.namespace,
                alias: event.alias.clone(),
                bound: None,
                origin_inches: event.origin_inches,
                emitter: sound_entity(event.snd_ent, local),
                class,
                pitch_scale,
                volume_scale: 1.0,
                fallbacks: event.fallback.iter().cloned().collect(),
            },
        );
    }
}

fn play_footstep_messages(audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        drop_without_bank(
            audio
                .footsteps
                .read(&mut audio.footstep_cursor)
                .map(|e| (e.sound.alias, e.sound.event)),
            &mut audio.start_decisions,
        );
        return;
    };
    for message in audio.footsteps.read(&mut audio.footstep_cursor) {
        let event = &message.sound;
        let outcome = play_surface_alias_chain(
            &bank.0,
            event,
            runtime,
            &mut audio.cue_feedback,
            &mut audio.start_decisions,
        );
        if outcome.allows_binding_fallback() {
            audio.missing_alias_gaps.record(event.alias);
            audio.missing_alias_gaps.record(event.fallback);
        }
    }
}

pub(crate) fn play_weapon_sound_messages(audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        drop_without_bank(
            audio
                .weapon_sounds
                .read(&mut audio.weapon_sound_cursor)
                .map(|e| (e.alias.as_str(), e.event)),
            &mut audio.start_decisions,
        );
        return;
    };
    for event in audio.weapon_sounds.read(&mut audio.weapon_sound_cursor) {
        let outcome = play_oneshot_recorded(
            runtime,
            &mut audio.cue_feedback,
            &mut audio.start_decisions,
            crate::cue_execution::CueTrigger {
                force_master: false,
                event: event.event,
                bank: Arc::clone(&bank.0),
                namespace: event.namespace,
                alias: event.alias.clone(),
                bound: None,
                origin_inches: event.origin_inches,
                emitter: event.snd_ent,
                class: SoundClass::Weapon,
                pitch_scale: 1.0,
                volume_scale: 1.0,
                fallbacks: Vec::new(),
            },
        );
        if outcome.allows_binding_fallback() {
            audio.missing_alias_gaps.record(&event.alias);
        }
    }
}

fn play_bound_weapon_sounds(net: &NetState, audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        for _ in audio
            .bound_weapon_sounds
            .read(&mut audio.bound_weapon_sound_cursor)
        {}
        return;
    };
    let local = net.local_present_client.0;
    for event in audio
        .bound_weapon_sounds
        .read(&mut audio.bound_weapon_sound_cursor)
    {
        if event.bank_revision != bank.0.revision() {
            continue;
        }
        let Some(alias) = bank.0.name_at(event.index) else {
            continue;
        };
        let Some(namespace) = bank.0.namespace_of_alias(event.index) else {
            continue;
        };
        let outcome = play_oneshot_recorded(
            runtime,
            &mut audio.cue_feedback,
            &mut audio.start_decisions,
            crate::cue_execution::CueTrigger {
                force_master: false,
                event: event.event,
                bank: Arc::clone(&bank.0),
                namespace,
                alias: alias.to_owned(),
                bound: Some(event.index),
                origin_inches: event.origin_inches,
                emitter: sound_entity(event.snd_ent, local),
                class: SoundClass::Weapon,
                pitch_scale: 1.0,
                volume_scale: event.volume_scale,
                fallbacks: Vec::new(),
            },
        );
        if outcome.allows_binding_fallback() {
            audio.missing_alias_gaps.record(alias);
        }
    }
}

fn play_land_sound_messages(audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        drop_without_bank(
            audio
                .land_sounds
                .read(&mut audio.land_sound_cursor)
                .map(|e| (e.sound.alias, e.sound.event)),
            &mut audio.start_decisions,
        );
        return;
    };
    for message in audio.land_sounds.read(&mut audio.land_sound_cursor) {
        let event = &message.sound;
        let outcome = play_surface_alias_chain(
            &bank.0,
            event,
            runtime,
            &mut audio.cue_feedback,
            &mut audio.start_decisions,
        );
        if outcome.allows_binding_fallback() {
            audio.missing_alias_gaps.record(event.alias);
            audio.missing_alias_gaps.record(event.fallback);
        }
    }
}

fn drop_without_bank<'a>(
    aliases: impl Iterator<Item = (&'a str, Option<crate::AudioEvent>)>,
    decisions: &mut StartDecisions,
) {
    for (alias, event) in aliases {
        if !crate::AudioSilent::active() {
            diag::warn!(
                Audio,
                "audio: alias `{alias}` dropped — no SoundBank (typed gap)"
            );
        }
        decisions.record(StartDecision {
            event,
            namespace: FamilyId::IW4,
            alias: alias.to_owned(),
            variant: None,
            loaded_binding_origin: None,
            outcome: StartOutcome::Failed(StartFailure::BankMissing),
            secondary: None,
            detail: None,
        });
    }
}

fn play_surface_alias_chain(
    bank: &Arc<SoundCatalog>,
    sound: &SurfaceSound,
    runtime: &AudioRuntime,
    pending: &mut CueFeedback,
    decisions: &mut StartDecisions,
) -> StartOutcome {
    let candidates = crate::aliases::surface_alias_candidates(sound.alias);
    let Some(first) = candidates.first() else {
        return StartOutcome::Failed(StartFailure::MissingAlias);
    };
    play_oneshot_recorded(
        runtime,
        pending,
        decisions,
        crate::cue_execution::CueTrigger {
            force_master: false,
            event: sound.event,
            bank: Arc::clone(bank),
            namespace: FamilyId::IW4,
            alias: (*first).to_owned(),
            bound: None,
            origin_inches: sound.origin_inches,
            emitter: sound.snd_ent,
            class: SoundClass::World,
            pitch_scale: 1.0,
            volume_scale: sound.volume_scale,
            fallbacks: candidates[1..]
                .iter()
                .map(|name| (*name).to_owned())
                .collect(),
        },
    )
}

pub fn world_oneshot_pan(ear: Vec3, listener_right: Vec3, emitter: Vec3) -> f32 {
    crate::spatial::pan(
        ear.to_array(),
        listener_right.to_array(),
        emitter.to_array(),
    )
}

pub fn world_oneshot_channel_gains(
    ear: Vec3,
    listener_right: Vec3,
    emitter: Vec3,
    atten: f32,
) -> (f32, f32) {
    crate::spatial::channel_gains(
        ear.to_array(),
        listener_right.to_array(),
        emitter.to_array(),
        atten,
    )
}

fn collect_cue_decisions(audio: &mut AudioState) {
    audio.cue_feedback.cues.retain(|entry| {
        let Some(decision) = entry.handle.completion() else {
            return true;
        };
        diag::debug!(
            Audio,
            "cue playback: `{}` tick={:?} {:?} {:?}",
            decision.alias,
            decision.event.map(|event| event.tick),
            decision.outcome,
            decision.detail
        );
        if decision.outcome.allows_binding_fallback() {
            audio.missing_alias_gaps.record(&decision.alias);
        }
        audio.start_decisions.record(decision);
        false
    });
}

pub(crate) fn play_oneshot_recorded(
    runtime: &AudioRuntime,
    pending: &mut CueFeedback,
    decisions: &mut StartDecisions,
    trigger: crate::cue_execution::CueTrigger,
) -> StartOutcome {
    let event = trigger.event;
    let namespace = trigger.namespace;
    let alias = trigger.alias.clone();
    let handle = runtime.trigger_cue(trigger);
    let outcome = StartOutcome::Pending;
    pending.push(handle);
    decisions.record(StartDecision {
        event,
        namespace,
        alias,
        variant: None,
        loaded_binding_origin: None,
        outcome: outcome.clone(),
        secondary: None,
        detail: None,
    });
    outcome
}
