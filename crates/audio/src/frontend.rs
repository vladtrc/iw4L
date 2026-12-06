use std::sync::Arc;

use asset_audio::{SoundCatalog, load_mp_sound_bank};
use asset_transport::GamesRoot;
use assets::{NamespaceSoundIwd, NamespaceTrees};
use async_task::Task;
use frame::FrameState;
use futures_lite::future;

use crate::{AudioState, ClipStore, SoundClass, playback::play_oneshot_recorded};

pub struct FrontendAudio {
    pub bank: Arc<SoundCatalog>,
    pub clips: ClipStore,
}

const FRONTEND_SOUND_ZONE: &str = "iw4:code_post_gfx_mp";

struct FrontendAudioWalked {
    bank: Option<Arc<SoundCatalog>>,
    iwd: Arc<NamespaceSoundIwd>,
    lines: Vec<String>,
}

#[derive(Default)]
pub(crate) struct MenuSources {
    alias: Option<String>,
    next_version: u64,
    pub source: Option<crate::sources::DesiredSource>,
}

pub(crate) fn run_ui_audio(frame: &mut FrameState, audio: &mut AudioState) {
    play_ui_sound_messages(frame, audio);
    play_ui_music_messages(frame, audio);
}

#[derive(Default)]
pub struct FrontendAudioRuntime {
    task: Option<Task<FrontendAudioWalked>>,
}

impl FrontendAudioRuntime {
    pub fn update(
        &mut self,
        frame: &FrameState,
        audio: &mut AudioState,
        load: Option<&assets::LoadRuntime>,
    ) {
        if self.task.is_none()
            && audio.frontend_audio.is_none()
            && !asset_transport::iwpack::selected_pack_active()
            && !audio.silent
            && !load.is_some_and(|state| state.pending())
            && audio.sound_bank_compose.is_none()
            && frame.lifecycle.scope != frame::MatchScope::Loading
            && let Some(identity) = frame.launch_identity.as_ref()
            && !identity.games_root.as_os_str().is_empty()
        {
            let games = GamesRoot(identity.games_root.clone());
            self.task = Some(assets::spawn_load(async move {
                let mut lines = Vec::new();
                let bank = match load_mp_sound_bank(&games, FRONTEND_SOUND_ZONE) {
                    Ok(loaded) => {
                        lines.extend(loaded.gap_lines());
                        Some(Arc::new(loaded.catalog))
                    }
                    Err(error) => {
                        lines.push(format!("frontend sound bank: {error}"));
                        None
                    }
                };
                let (indices, open_lines) =
                    NamespaceSoundIwd::open(&NamespaceTrees::discover(&games));
                lines.extend(open_lines);
                FrontendAudioWalked {
                    bank,
                    iwd: Arc::new(indices),
                    lines,
                }
            }));
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        let Some(walked) = future::block_on(future::poll_once(task)) else {
            return;
        };
        self.task = None;
        // The source task may finish just before a packed map is activated.
        // Do not install a source bank with workers pinned to that new pack.
        if asset_transport::iwpack::selected_pack_active() {
            return;
        }
        for line in walked.lines {
            diag::info!(Audio, "audio: frontend {line}");
        }
        let Some(bank) = walked.bank else {
            diag::warn!(
                Audio,
                "audio: frontend sound bank did not build — the menu stays silent (typed gap)"
            );
            return;
        };
        let clips = ClipStore::start(Arc::clone(&bank), Some(walked.iwd));
        audio.frontend_audio = Some(FrontendAudio { bank, clips });
        diag::info!(Audio, "audio: frontend sound resident");
    }
}

fn resolve_ui_bank(audio: &AudioState) -> Option<Arc<SoundCatalog>> {
    audio
        .sound_bank
        .as_ref()
        .map(|bank| Arc::clone(&bank.0))
        .or_else(|| {
            if asset_transport::iwpack::selected_pack_active() {
                return None;
            }
            audio
                .frontend_audio
                .as_ref()
                .map(|frontend| Arc::clone(&frontend.bank))
        })
}

fn play_ui_sound_messages(frame: &mut FrameState, audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        frame.ui_play_sound.clear();
        return;
    };
    let bank = resolve_ui_bank(audio);
    let Some(bank) = bank else {
        for event in frame
            .ui_play_sound
            .drain(..)
            .filter(|_| !crate::AudioSilent::active())
        {
            diag::warn!(
                Audio,
                "audio: UiPlaySound `{}` dropped — no SoundBank (typed gap)",
                event.alias
            );
        }
        return;
    };
    let ns_default = audio
        .sound_bank_namespace
        .as_ref()
        .map_or(asset_core::FamilyId::IW4, |ns| ns.namespace);
    for event in frame.ui_play_sound.drain(..) {
        if event.alias.is_empty() {
            continue;
        }
        let (ns, alias) = crate::aliases::match_ui_alias(ns_default, &event.alias);
        let outcome = play_oneshot_recorded(
            runtime,
            &mut audio.frontend_cue_feedback,
            &mut audio.start_decisions,
            crate::cue_execution::CueTrigger {
                force_master: false,
                event: None,
                bank: Arc::clone(&bank),
                namespace: ns,
                alias: alias.to_owned(),
                bound: None,
                origin_inches: None,
                emitter: Some(crate::SND_ENT_LOCAL),
                class: SoundClass::Ui,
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

fn play_ui_music_messages(frame: &mut FrameState, audio: &mut AudioState) {
    if frame.lifecycle.scope != frame::MatchScope::Absent {
        frame.ui_play_music.clear();
        frame.ui_stop_music.clear();
        audio.menu_sources.alias = None;
        audio.menu_sources.source = None;
        return;
    }
    if !frame.ui_stop_music.is_empty() {
        frame.ui_stop_music.clear();
        audio.menu_sources.alias = None;
        audio.menu_sources.source = None;
    }
    for event in frame.ui_play_music.drain(..) {
        if !event.alias.is_empty() {
            audio.menu_sources.alias = Some(event.alias.clone());
        }
    }
    let Some(alias) = audio.menu_sources.alias.clone() else {
        return;
    };
    if audio
        .menu_sources
        .source
        .as_ref()
        .is_some_and(|source| source.cue.alias == alias)
    {
        return;
    }
    audio.menu_sources.source = None;
    let Some(bank) = resolve_ui_bank(audio) else {
        return;
    };
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(cue) = runtime.source_cue(crate::sources::SourceCueRequest {
        bank,
        namespace: asset_core::FamilyId::IW4,
        alias,
        emitter: None,
        scope: crate::backend::AudioScope::Menu,
        group: None,
    }) else {
        return;
    };
    audio.menu_sources.next_version = audio
        .menu_sources
        .next_version
        .checked_add(1)
        .expect("source version exhausted");
    audio.menu_sources.source = Some(crate::sources::DesiredSource {
        key: crate::sources::SourceKey {
            scope: crate::backend::AudioScope::Menu,
            object: 0,
            slot: 4,
        },
        version: audio.menu_sources.next_version,
        cue,
        origin_inches: None,
        start_frame: runtime.audio_frame(),
        gain: 0.55,
        rate: 1.0,
        audible: true,
    });
}
