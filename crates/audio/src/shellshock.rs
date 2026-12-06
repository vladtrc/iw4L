use asset_core::FamilyId;
use frame::{AppScreen, FrameState};
use hud_iw4::shellshock_remaining_ms;
use net::NetState;

use crate::AudioState;
use crate::sources::{DesiredSource, SourceCueRequest, SourceKey};
use crate::{PlayAlias, SND_ENT_LOCAL};

#[derive(Default)]
pub(crate) struct ShellshockSources {
    pub source: Option<DesiredSource>,
    context: Option<(u32, u32)>,
    next_version: u64,
    was_active: bool,
}

pub(crate) fn update_shellshock_tinnitus(
    frame: &FrameState,
    net: &NetState,
    audio: &mut AudioState,
) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let runs_client = frame.role.runs_client();
    let local_id = runs_client.then_some(net.local_present_client.0.0);
    let life = runs_client
        .then_some(net.local_present_client.0)
        .and_then(|local| {
            net.presented
                .snapshot()?
                .meta
                .for_client(local)
                .map(|meta| meta.life_sequence.0)
        });
    let died = frame
        .life_ended
        .read(&mut audio.life_ended_shellshock_cursor)
        .any(|ev| local_id == Some(ev.client) && life == Some(ev.life));
    if !matches!(frame.screen, AppScreen::InGame) || !runs_client {
        audio.shellshock_sources.source = None;
        audio.shellshock_sources.context = None;
        audio.shellshock_sources.was_active = false;
        return;
    }
    let local = net.local_present_client.0;
    let context = (local.0, life.unwrap_or(0));
    if audio.shellshock_sources.context != Some(context) {
        audio.shellshock_sources.source = None;
        audio.shellshock_sources.was_active = false;
        audio.shellshock_sources.context = Some(context);
    }
    let alive = net.presented.alive_player(local).is_some();
    let remaining = net
        .presented
        .player(local)
        .map(|ps| {
            shellshock_remaining_ms(
                net.frame_clock.time(),
                ps.shellshock_time,
                ps.shellshock_duration,
            )
        })
        .unwrap_or(0);
    let Some(parms) = net
        .presented
        .shellshock(local)
        .map(|shock| shock.sound.clone())
    else {
        audio.shellshock_sources.source = None;
        audio.shellshock_sources.was_active = false;
        return;
    };
    let want = remaining > 0 && parms.affect && alive && !died;
    if want {
        let same = audio
            .shellshock_sources
            .source
            .as_ref()
            .is_some_and(|source| source.cue.alias == parms.loop_alias);
        if !same {
            audio.shellshock_sources.source = None;
            if let Some(bank) = audio.sound_bank.as_ref()
                && let Some(cue) = runtime.source_cue(SourceCueRequest {
                    bank: bank.0.clone(),
                    namespace: FamilyId::IW4,
                    alias: parms.loop_alias.clone(),
                    emitter: Some(local.0),
                    scope: crate::backend::AudioScope::Match,
                    group: None,
                })
            {
                audio.shellshock_sources.next_version = audio
                    .shellshock_sources
                    .next_version
                    .checked_add(1)
                    .expect("source version exhausted");
                audio.shellshock_sources.source = Some(DesiredSource {
                    key: SourceKey {
                        scope: crate::backend::AudioScope::Match,
                        object: u64::from(local.0),
                        slot: 5,
                    },
                    version: audio.shellshock_sources.next_version,
                    cue,
                    origin_inches: None,
                    start_frame: runtime.audio_frame(),
                    gain: 1.0,
                    rate: 1.0,
                    audible: true,
                });
            }
        }
        audio.shellshock_sources.was_active = true;
        return;
    }
    if audio.shellshock_sources.was_active {
        audio.shellshock_sources.source = None;
        let alias = if died || !alive {
            &parms.abort_alias
        } else {
            &parms.end_alias
        };
        audio
            .alias_commands
            .push(crate::AliasCommand::Play(PlayAlias {
                event: None,
                namespace: FamilyId::IW4,
                alias: alias.to_owned(),
                fallback: None,
                origin_inches: None,
                snd_ent: Some(SND_ENT_LOCAL),
            }));
    }
    audio.shellshock_sources.was_active = false;
}
