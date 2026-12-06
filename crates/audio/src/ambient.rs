use std::sync::Arc;

use asset_audio::SoundCatalog;
use asset_core::FamilyId;
use asset_transport::GamesRoot;
use assets::{NamespaceSoundIwd, NamespaceTrees};
use async_task::Task;
use frame::FrameState;
use futures_lite::future;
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

const SOUND_BANK_COMPOSE_STALL: std::time::Duration = std::time::Duration::from_secs(20);

pub(crate) struct SoundBankCompose {
    match_key: frame::MatchKey,
    zone: String,
    families: frame::AssetFamiliesValue,
    iwd: IwdOpen,
    bank: Option<Task<ComposedBank>>,
    common_profile_id: u64,
    started: std::time::Instant,
    wait: Option<SoundBankWait>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SoundBankWaitStage {
    Archives,
    MapSound,
    Composition,
}

struct SoundBankWait {
    stage: SoundBankWaitStage,
    started: std::time::Instant,
    reported: bool,
    progress: Option<Vec<asset_transport::StageSnapshot>>,
    sampled_at: Option<std::time::Instant>,
}

impl SoundBankWait {
    fn update(
        wait: &mut Option<Self>,
        stage: SoundBankWaitStage,
        now: std::time::Instant,
        progress: Option<&asset_transport::LoadProgress>,
    ) -> Option<std::time::Duration> {
        if wait.as_ref().is_none_or(|wait| wait.stage != stage) {
            *wait = Some(Self {
                stage,
                started: now,
                reported: false,
                progress: None,
                sampled_at: None,
            });
        }
        let wait = wait.as_mut()?;
        if stage == SoundBankWaitStage::MapSound
            && let Some(progress) = progress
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
        if !wait.reported && elapsed >= SOUND_BANK_COMPOSE_STALL {
            wait.reported = true;
            Some(elapsed)
        } else {
            None
        }
    }
}

enum IwdOpen {
    Opening(Task<(NamespaceSoundIwd, Vec<String>)>),
    Open(Arc<NamespaceSoundIwd>),
}

struct ComposedBank {
    loaded: Result<(Arc<SoundCatalog>, usize), String>,
    namespace: FamilyId,
}

#[derive(Default)]
pub(crate) struct ResidentSoundBank(Option<ResidentBank>);

struct ResidentBank {
    zone: String,
    families: frame::AssetFamiliesValue,
    iwd: Arc<NamespaceSoundIwd>,
}

pub(crate) struct SoundBankNamespace {
    pub(crate) zone: String,
    pub(crate) namespace: FamilyId,
}

pub(crate) fn start_sound_bank_compose(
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
    let games = GamesRoot(identity.games_root.clone());
    let zone = accepted.zone.clone();
    let opened_zone = zone.clone();
    let families = accepted.families.clone();

    let iwd = match audio
        .resident_sound_bank
        .0
        .as_ref()
        .filter(|resident| resident.zone == zone && resident.families == families)
    {
        Some(resident) => {
            diag::info!(Audio, "audio: sound archives for `{zone}` reused");
            IwdOpen::Open(Arc::clone(&resident.iwd))
        }
        None => {
            let families = families.clone();
            IwdOpen::Opening(assets::spawn_load(async move {
                let mut trees = NamespaceTrees::discover(&games);
                if let Ok(zone) = asset_transport::find_zone_file(&games, &opened_zone) {
                    trees.adopt_zone(&zone.path);
                }
                trees.retain(|ns| families.enabled(ns.as_str()));
                NamespaceSoundIwd::open(&trees)
            }))
        }
    };
    if frame.lifecycle.scope == frame::MatchScope::Loading {
        audio.sound_bank_compose = Some(SoundBankCompose {
            match_key: accepted.match_key,
            zone,
            families,
            iwd,
            bank: None,
            common_profile_id: 0,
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
    let Some(compose) = audio.sound_bank_compose.as_mut() else {
        return;
    };

    let identity_zone = frame
        .launch_identity
        .as_ref()
        .map(|identity| identity.zone.as_str());
    if let Some(zone) = identity_zone.filter(|zone| *zone != compose.zone) {
        diag::warn!(
            Audio,
            "audio: launch identity says `{zone}` while the accepted load walked `{}` — installing on the load key",
            compose.zone
        );
    }

    if let IwdOpen::Opening(task) = &mut compose.iwd
        && let Some((indices, lines)) = future::block_on(future::poll_once(task))
    {
        for line in lines {
            diag::info!(Audio, "{line}");
        }
        compose.iwd = IwdOpen::Open(Arc::new(indices));
    }
    if compose.bank.is_none()
        && let Some(arrived) = map_sound.as_mut()
        && arrived.match_key == compose.match_key
    {
        compose.common_profile_id = arrived.common_profile_id;
        let map = std::mem::replace(&mut arrived.sound, Err(String::new()));
        let namespace = arrived.namespace;
        let gaps = arrived.gaps;
        *map_sound = None;

        compose.bank = Some(assets::spawn_load(async move {
            ComposedBank {
                loaded: map.map(|catalog| (Arc::new(catalog), gaps)),
                namespace,
            }
        }));
    }

    let composed = match (&compose.iwd, compose.bank.as_mut()) {
        (IwdOpen::Open(_), Some(bank)) => future::block_on(future::poll_once(bank)),
        _ => None,
    };
    let Some(composed) = composed else {
        let stage = match (&compose.iwd, &compose.bank) {
            (IwdOpen::Opening(_), _) => SoundBankWaitStage::Archives,
            (IwdOpen::Open(_), None) => SoundBankWaitStage::MapSound,
            (IwdOpen::Open(_), Some(_)) => SoundBankWaitStage::Composition,
        };
        let progress = process
            .and_then(|state| state.process.as_ref())
            .filter(|process| process.match_key == compose.match_key)
            .map(|process| &process.progress);
        if let Some(elapsed) = SoundBankWait::update(
            &mut compose.wait,
            stage,
            std::time::Instant::now(),
            progress,
        ) {
            diag::warn!(
                Audio,
                "audio: sound bank for `{}` waiting on {stage:?} with no preparation progress for {:.0}s; audio readiness is pending",
                compose.zone,
                elapsed.as_secs_f32()
            );
        }
        return;
    };
    let compose = audio.sound_bank_compose.take().expect("compose present");
    let IwdOpen::Open(iwd) = compose.iwd else {
        unreachable!("the bank is polled only once the archives are open");
    };
    let ComposedBank { loaded, namespace } = composed;
    match loaded {
        Ok((bank, gaps)) => {
            audio.loading_audio.status = LoadingAudioStatus::Ready;
            if iwd.is_empty() {
                diag::warn!(
                    Audio,
                    "audio: no IWD sound archives for `{}` — streamed aliases will gap",
                    compose.zone
                );
            }
            let sound_iwd = SoundIwd(Arc::clone(&iwd));
            audio.resident_sound_bank.0 = Some(ResidentBank {
                zone: compose.zone.clone(),
                families: compose.families.clone(),
                iwd: Arc::clone(&iwd),
            });
            let new_clips = crate::ClipStore::start_with_common(
                Arc::clone(&bank),
                Some(iwd),
                compose.common_profile_id,
                Some(audio.resident_clip_cache.clone()),
            );

            diag::info!(
                Audio,
                "audio: sound bank ready for {} ({} zone gaps) in {:.0}ms",
                compose.zone,
                gaps,
                compose.started.elapsed().as_secs_f32() * 1000.0
            );
            let sound_namespace = SoundBankNamespace {
                zone: compose.zone.clone(),
                namespace,
            };
            if frame.lifecycle.scope == frame::MatchScope::Loading {
                audio.prepared_match_audio = Some(PreparedMatchAudio {
                    match_key: compose.match_key,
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
                compose.zone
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
    for (object, slot, alias, origin, gain, group) in
        rows.take(crate::runtime::LOGICAL_INSTANCES)
    {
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
