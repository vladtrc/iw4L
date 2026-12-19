use asset_core::FamilyId;
use frame::FrameState;
use net::NetState;
use playerstate_iw4::{breath_hold_time_ms, weap_flags};

use crate::AudioState;
use crate::sources::{DesiredSource, SourceCueRequest, SourceKey};
use crate::{AliasCommand, PlayAlias};

#[derive(Default)]
pub(crate) struct BreathAudio {
    active: bool,
    holding: bool,
    selection: Option<(FamilyId, asset_game::BreathCuePolicy)>,
    heartbeat_at: i32,
}

#[derive(Default)]
pub(crate) struct BreathSources {
    pub source: Option<DesiredSource>,
    context: Option<(u32, u32)>,
    next_version: u64,
}

pub(crate) fn update(
    frame: &FrameState,
    net: &NetState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let client = frame
        .role
        .runs_client()
        .then_some(net.local_present_client.0);
    let life = client.and_then(|client| {
        net.presented
            .snapshot()?
            .meta
            .for_client(client)
            .map(|meta| meta.life_sequence.0)
    });
    let context = client.zip(life).map(|(client, life)| (client.0, life));
    if audio.breath_sources.context != context {
        if audio.breath_audio.active {
            stop_aliases(
                &mut audio.alias_commands,
                audio.breath_audio.selection,
                audio.breath_sources.context.map(|(client, _)| client),
            );
        }
        audio.breath_sources.source = None;
        audio.breath_sources.context = context;
        audio.breath_audio = BreathAudio::default();
    }
    let died = frame
        .life_ended
        .read(&mut audio.life_ended_breath_cursor)
        .any(|event| {
            client.is_some_and(|client| event.client == client.0) && life == Some(event.life)
        });
    let ps = client
        .and_then(|client| net.presented.alive_player(client))
        .filter(|_| !frame.view_subject.in_killcam());
    if died || !matches!(frame.screen, frame::AppScreen::InGame) || ps.is_none() {
        if audio.breath_audio.active {
            stop_aliases(
                &mut audio.alias_commands,
                audio.breath_audio.selection,
                client.map(|client| client.0),
            );
        }
        audio.breath_sources.source = None;
        audio.breath_sources.context = None;
        audio.breath_audio = BreathAudio::default();
        return;
    }
    let holding = ps.is_some_and(|p| p.weap_flags & weap_flags::HOLD_BREATH != 0);
    let selection = ps.and_then(|ps| {
        let policy = weapons?
            .registry()
            .semantic_policy_of(playerstate_iw4::get_viewmodel_weapon_index(ps))?;
        Some((policy.cue_namespace, policy.breath_cues))
    });
    let Some((ns, cues)) = selection else {
        if audio.breath_audio.active {
            stop_aliases(
                &mut audio.alias_commands,
                audio.breath_audio.selection,
                client.map(|client| client.0),
            );
        }
        audio.breath_sources.source = None;
        audio.breath_audio = BreathAudio::default();
        return;
    };
    let changed = audio.breath_audio.selection != selection;
    if audio.breath_audio.active && changed {
        stop_aliases(
            &mut audio.alias_commands,
            audio.breath_audio.selection,
            client.map(|client| client.0),
        );
        audio.breath_sources.source = None;
    }
    if audio.breath_audio.holding && !holding && !changed {
        audio.breath_sources.source = None;
        for alias in [cues.inhale, cues.heartbeat] {
            audio.alias_commands.push(AliasCommand::Stop {
                namespace: ns,
                alias: alias.to_owned(),
                snd_ent: Some(crate::SND_ENT_LOCAL),
            });
        }
        if let Some(ps) = ps {
            let alias = if ps.hold_breath_timer > breath_hold_time_ms(ps) {
                cues.gasp
            } else {
                cues.exhale
            };
            audio
                .alias_commands
                .push(AliasCommand::Play(sound(ns, alias)));
        }
    }
    if holding && (!audio.breath_audio.holding || changed) {
        audio
            .alias_commands
            .push(AliasCommand::Play(sound(ns, cues.inhale)));
        audio.breath_audio.heartbeat_at = ps.map_or(0, |p| p.command_time).saturating_add(1000);
    }
    if holding
        && let Some(ps) = ps
        && audio.breath_sources.source.is_none()
        && ps.command_time >= audio.breath_audio.heartbeat_at
    {
        let looping = audio.sound_bank.as_ref().is_some_and(|bank| {
            bank.0.index_in(ns, cues.heartbeat).is_some_and(|index| {
                bank.0.sound_at(index).is_some_and(|sound| {
                    (0..sound.aliases.len()).any(|variant| {
                        bank.0
                            .playback_policy(index, variant)
                            .is_some_and(|policy| policy.looping().is_looping())
                    })
                })
            })
        });
        if looping {
            if let Some(bank) = audio.sound_bank.as_ref()
                && let Some(cue) = runtime.source_cue(SourceCueRequest {
                    bank: bank.0.clone(),
                    namespace: ns,
                    alias: cues.heartbeat.into(),
                    emitter: client.map(|client| client.0),
                    scope: crate::backend::AudioScope::Match,
                    group: None,
                })
            {
                audio.breath_sources.next_version = audio
                    .breath_sources
                    .next_version
                    .checked_add(1)
                    .expect("source version exhausted");
                audio.breath_sources.source = Some(DesiredSource {
                    key: SourceKey {
                        scope: crate::backend::AudioScope::Match,
                        object: u64::from(client.expect("alive client").0),
                        slot: 6,
                    },
                    version: audio.breath_sources.next_version,
                    cue,
                    origin_inches: None,
                    start_frame: runtime.audio_frame(),
                    gain: 1.0,
                    rate: 1.0,
                    audible: true,
                });
            }
        } else {
            audio
                .alias_commands
                .push(AliasCommand::Play(sound(ns, cues.heartbeat)));
            audio.breath_audio.heartbeat_at = ps.command_time.saturating_add(1000);
        }
    }
    audio.breath_audio.active = true;
    audio.breath_audio.holding = holding;
    audio.breath_audio.selection = selection;
}

fn stop_aliases(
    play: &mut Vec<AliasCommand>,
    selection: Option<(FamilyId, asset_game::BreathCuePolicy)>,
    client: Option<u32>,
) {
    let Some((namespace, cues)) = selection else {
        return;
    };
    for alias in cues.aliases() {
        play.push(AliasCommand::Stop {
            namespace,
            alias: alias.to_owned(),
            snd_ent: client,
        });
    }
}

fn sound(namespace: FamilyId, alias: &str) -> PlayAlias {
    PlayAlias {
        event: None,
        namespace,
        alias: alias.to_owned(),
        fallback: None,
        origin_inches: None,
        snd_ent: Some(crate::SND_ENT_LOCAL),
    }
}
