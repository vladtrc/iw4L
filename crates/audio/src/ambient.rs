use std::sync::Arc;

use asset_core::FamilyId;
use assets::NamespaceSoundIwd;
use frame::FrameState;
use net::NetState;

use crate::AudioState;
use crate::backend::AudioScope;
use crate::playback::SoundBank;
use crate::sources::{DesiredSource, SourceCueRequest, SourceKey, SourceRenderGroup};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionMapScriptSound(pub asset_audio::MapScriptSoundFacts);

#[derive(Clone, Debug, Default)]
pub struct CreateFxOneshotEmitters(pub Vec<asset_audio::CreateFxOneshot>);

pub(crate) const MAP_BED_SLOT: u32 = 2;
const MAP_EMITTER_SLOT: u32 = 3;

#[derive(Default)]
pub(crate) struct MapSources {
    pub desired: Vec<DesiredSource>,
}

#[derive(Clone)]
pub struct SoundIwd(pub Arc<NamespaceSoundIwd>);

#[derive(Default)]
pub struct MapAmbientBooted(pub bool);

#[derive(Default)]
pub struct LoadingAudio {
    owner: Option<frame::MatchKey>,
    attempted: Option<frame::MatchKey>,
    status: LoadingAudioStatus,
}

impl LoadingAudio {
    pub fn owns(&self, key: frame::MatchKey) -> bool {
        self.owner == Some(key)
    }

    pub fn status(&self) -> &LoadingAudioStatus {
        &self.status
    }
}

const SOUND_BANK_WAIT_STALL: std::time::Duration = std::time::Duration::from_secs(20);

pub(crate) struct PendingSoundBank {
    match_key: frame::MatchKey,
    zone: String,
    started: std::time::Instant,
    wait: Option<SoundBankWait>,
}

struct SoundBankWait {
    started: std::time::Instant,
    reported: bool,
    progress: Option<Vec<asset_transport::StageSnapshot>>,
    sampled_at: Option<std::time::Instant>,
}

impl SoundBankWait {
    fn update(
        wait: &mut Option<Self>,
        now: std::time::Instant,
        progress: Option<&asset_transport::LoadProgress>,
    ) -> Option<std::time::Duration> {
        if wait.is_none() {
            *wait = Some(Self {
                started: now,
                reported: false,
                progress: None,
                sampled_at: None,
            });
        }
        let wait = wait.as_mut()?;
        if let Some(progress) = progress
            && wait.sampled_at.is_none_or(|sampled| {
                now.saturating_duration_since(sampled) >= std::time::Duration::from_secs(1)
            })
        {
            let stages: Vec<_> = progress
                .snapshot()
                .stages
                .into_iter()
                .filter(|stage| {
                    use asset_transport::StageId;
                    matches!(
                        stage.key.id,
                        StageId::MapAssets
                            | StageId::CommonAssets
                            | StageId::Localization
                            | StageId::Images
                            | StageId::Audio
                    )
                })
                .collect();
            if wait.progress.as_ref() != Some(&stages) {
                wait.started = now;
                wait.reported = false;
                wait.progress = Some(stages);
            }
            wait.sampled_at = Some(now);
        }
        let elapsed = now.saturating_duration_since(wait.started);
        if !wait.reported && elapsed >= SOUND_BANK_WAIT_STALL {
            wait.reported = true;
            Some(elapsed)
        } else {
            None
        }
    }
}

pub(crate) struct SoundBankNamespace {
    pub(crate) zone: String,
    pub(crate) namespace: FamilyId,
}

pub(crate) fn await_prepared_sound_bank(
    frame: &FrameState,
    audio: &mut AudioState,
    load: Option<&assets::LoadRuntime>,
) {
    let Some(accepted) = load.and_then(|state| state.accepted.as_ref()) else {
        return;
    };
    if audio.loading_audio.attempted == Some(accepted.match_key) {
        return;
    }
    audio.loading_audio.owner = Some(accepted.match_key);
    audio.loading_audio.status = LoadingAudioStatus::Pending;
    if audio.silent {
        audio.loading_audio.status = LoadingAudioStatus::Ready;
        audio.loading_audio.attempted = Some(accepted.match_key);
        return;
    }
    let Some(identity) = frame.launch_identity.as_ref() else {
        return;
    };
    if accepted.zone.is_empty() || identity.games_root.as_os_str().is_empty() {
        return;
    }
    audio.loading_audio.attempted = Some(accepted.match_key);
    if frame.lifecycle.scope == frame::MatchScope::Loading {
        audio.pending_sound_bank = Some(PendingSoundBank {
            match_key: accepted.match_key,
            zone: accepted.zone.clone(),
            started: std::time::Instant::now(),
            wait: None,
        });
    }
}

pub(crate) fn install_sound_bank(
    frame: &FrameState,
    audio: &mut AudioState,
    process: Option<&assets::LoadRuntime>,
    map_sound: &mut Option<assets::PreparedMatchSound>,
) {
    let Some(pending) = audio.pending_sound_bank.as_mut() else {
        return;
    };

    let identity_zone = frame
        .launch_identity
        .as_ref()
        .map(|identity| identity.zone.as_str());
    if let Some(zone) = identity_zone.filter(|zone| *zone != pending.zone) {
        diag::warn!(
            Audio,
            "audio: launch identity says `{zone}` while the accepted load walked `{}` — installing on the load key",
            pending.zone
        );
    }

    if !map_sound
        .as_ref()
        .is_some_and(|arrived| arrived.match_key == pending.match_key)
    {
        let progress = process
            .and_then(|state| state.process.as_ref())
            .filter(|process| process.match_key == pending.match_key)
            .map(|process| &process.progress);
        if let Some(elapsed) =
            SoundBankWait::update(&mut pending.wait, std::time::Instant::now(), progress)
        {
            diag::warn!(
                Audio,
                "audio: waiting for prepared sound bank for `{}` with no preparation progress for {:.0}s",
                pending.zone,
                elapsed.as_secs_f32()
            );
        }
        return;
    }
    let pending = audio
        .pending_sound_bank
        .take()
        .expect("pending sound bank present");
    let arrived = map_sound.take().expect("prepared bank present");
    let namespace = arrived.namespace;
    let common_profile_id = arrived.common_profile_id;
    let loaded = arrived.sound;
    match loaded {
        Ok(assets::PreparedSoundBank {
            catalog: bank,
            iwd,
            gaps,
        }) => {
            audio.loading_audio.status = LoadingAudioStatus::Ready;
            if iwd.is_empty() {
                diag::warn!(
                    Audio,
                    "audio: no IWD sound archives for `{}` — streamed aliases will gap",
                    pending.zone
                );
            }
            let sound_iwd = SoundIwd(Arc::clone(&iwd));
            let new_clips = crate::ClipStore::start_with_common(
                Arc::clone(&bank),
                Some(iwd),
                common_profile_id,
                Some(audio.resident_clip_cache.clone()),
            );

            diag::info!(
                Audio,
                "audio: sound bank ready for {} ({} zone gaps) in {:.0}ms",
                pending.zone,
                gaps,
                pending.started.elapsed().as_secs_f32() * 1000.0
            );
            let sound_namespace = SoundBankNamespace {
                zone: pending.zone.clone(),
                namespace,
            };
            if frame.lifecycle.scope == frame::MatchScope::Loading {
                audio.prepared_match_audio = Some(PreparedMatchAudio {
                    match_key: pending.match_key,
                    iwd: sound_iwd,
                    clips: new_clips,
                    bank: SoundBank(bank),
                    namespace: sound_namespace,
                });
            }
        }
        Err(e) => {
            audio.loading_audio.status = LoadingAudioStatus::Failed(e.to_string());
            diag::warn!(
                Audio,
                "audio: sound bank load failed for {}: {e}",
                pending.zone
            );
        }
    }
}

pub(crate) fn boot_map_ambient_once(
    frame: &FrameState,
    net: &NetState,
    audio: &mut AudioState,
    loading: Option<&assets::LoadingScreen>,
) {
    if audio.map_ambient_booted.0 {
        return;
    }
    if loading.is_some_and(|screen| !screen.is_complete()) {
        return;
    }
    if !audio.ready.0.is_ready() {
        return;
    }
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        return;
    };
    let Some(identity) = frame.launch_identity.as_ref() else {
        return;
    };
    if identity.zone.is_empty() {
        return;
    }
    let Some(namespace) = audio
        .sound_bank_namespace
        .as_ref()
        .filter(|ns| ns.zone == identity.zone)
    else {
        return;
    };
    let scripted = net
        .presented
        .snapshot()
        .is_some_and(|s| s.meta.objectives.ambient.is_some());
    let ambient_alias = audio
        .session_map_script_sound
        .as_ref()
        .and_then(|facts| facts.0.ambient_alias.as_deref())
        .filter(|_| !scripted);
    if runtime.media_for_bank(&bank.0).is_none() {
        return;
    }
    audio.map_sources.desired.clear();
    let rows = ambient_alias
        .into_iter()
        .map(|alias| (0, MAP_BED_SLOT, alias.to_owned(), None, 0.55, None))
        .chain(
            bank.0
                .createfx_loop_sounds(namespace.namespace, &identity.zone)
                .into_iter()
                .enumerate()
                .map(|(ordinal, emitter)| {
                    (
                        ordinal as u64,
                        MAP_EMITTER_SLOT,
                        emitter.soundalias,
                        Some(emitter.origin_inches),
                        1.0,
                        Some(SourceRenderGroup::MapEmitter),
                    )
                }),
        );
    for (object, slot, alias, origin, gain, group) in rows.take(crate::runtime::LOGICAL_INSTANCES) {
        let Some(cue) = runtime.source_cue(SourceCueRequest {
            bank: bank.0.clone(),
            namespace: namespace.namespace,
            alias,
            emitter: None,
            scope: AudioScope::Match,
            group,
        }) else {
            continue;
        };
        audio.map_sources.desired.push(DesiredSource {
            key: SourceKey {
                scope: AudioScope::Match,
                object,
                slot,
            },
            version: 1,
            cue,
            origin_inches: origin,
            start_frame: runtime.audio_frame(),
            gain,
            rate: 1.0,
            audible: true,
        });
    }
    audio.createfx_oneshot_emitters = Some(CreateFxOneshotEmitters(
        bank.0
            .createfx_oneshots(namespace.namespace, &identity.zone),
    ));
    audio.map_ambient_booted.0 = true;
    perf::instant!("ambient_boot", "iw4l.sim", |ctx| {
        let (zone, alias): (&str, Option<&str>) = (&identity.zone, ambient_alias);
        ctx.arg("zone", zone);
        ctx.arg("alias", alias);
    });
    diag::info!(
        Audio,
        "audio: map ambient boot complete for {}",
        identity.zone
    );
}

#[derive(Default)]
pub enum LoadingAudioStatus {
    #[default]
    Pending,
    Ready,
    Failed(String),
}

pub struct PreparedMatchAudio {
    pub match_key: frame::MatchKey,
    iwd: SoundIwd,
    clips: crate::ClipStore,
    bank: SoundBank,
    namespace: SoundBankNamespace,
}

impl PreparedMatchAudio {
    pub(crate) fn into_parts(self) -> (SoundIwd, crate::ClipStore, SoundBank, SoundBankNamespace) {
        (self.iwd, self.clips, self.bank, self.namespace)
    }
}
