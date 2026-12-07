mod facts;
mod identity;
mod manifest;
mod observations;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::engine_state::EngineState;

struct Run {
    artifacts: PathBuf,
    progress: asset_transport::LoadProgress,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);
static ENABLED: OnceLock<bool> = OnceLock::new();
static FINISHED: AtomicBool = AtomicBool::new(false);

pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| perf::switch("IW4L_BENCH"))
}

pub fn arm() {
    asset_transport::load_jobs::arm(enabled());
}

#[derive(Default)]
pub(crate) struct ManifestRegistration {
    pub(crate) announce: bool,
    pub(crate) benchmark: bool,
}

#[derive(Default)]
pub(crate) struct ManifestRuntime {
    registration: ManifestRegistration,
    announced: bool,
    last: Option<(bool, bool, bool)>,
    ready: u32,
    playable: bool,
}

impl ManifestRuntime {
    pub(crate) fn from_registration(registration: ManifestRegistration) -> Self {
        Self {
            registration,
            ..Default::default()
        }
    }

    pub(crate) fn update(&mut self, state: &mut EngineState) {
        if self.registration.announce {
            facts::announce(&mut self.announced, state);
        }
        if self.registration.benchmark {
            facts::collect(state);
            self.observe(state);
        }
    }
}

pub fn announce_runtime(state: &mut EngineState) {
    state.manifest_registration.announce = true;
}

pub fn insert(
    state: &mut EngineState,
    zone: &str,
    demo: Option<&str>,
    role: &str,
    artifacts: &Path,
    progress: asset_transport::LoadProgress,
) {
    facts::workload(zone, demo, role);
    facts::scheduling(&state.config);
    identity::spawn(
        demo.map(Path::new),
        artifacts.parent().unwrap_or_else(|| Path::new(".")),
    );
    let filename: String = zone
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let filename = filename.trim_start_matches('.');
    let screenshot = artifacts.join("screenshots/bench").join(format!(
        "{}.png",
        if filename.is_empty() {
            "unknown"
        } else {
            filename
        }
    ));
    if let Some(parent) = screenshot.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        diag::error!(Launch, "create {}: {error}", parent.display());
        return;
    }
    let _ = std::fs::remove_file(&screenshot);
    state
        .render
        .capture_queue
        .push(render_frontend::composition::diag::capture::CaptureRequest {
            path: screenshot,
            exit_after_capture: false,
            any_screen: false,
        });
    *RUN.lock().unwrap_or_else(|p| p.into_inner()) = Some(Run {
        artifacts: artifacts.to_owned(),
        progress,
    });
    // Exit hooks run in reverse registration order: observations precede the trace flush.
    diag::exit::at_exit(finish);
    state.manifest_registration.benchmark = true;
}

pub fn finish() {
    if FINISHED.swap(true, Ordering::SeqCst) {
        return;
    }
    let guard = RUN.lock().unwrap_or_else(|p| p.into_inner());
    let Some(run) = guard.as_ref() else {
        return;
    };
    let load_jobs = observations::write(&run.progress);
    let _ = perf::flush();
    let Ok(dir) = perf::run::dir() else {
        return;
    };
    let path = dir.join("manifest.json");
    let mut value: serde_json::Value = std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    let facts = manifest::build(
        &facts::snapshot(),
        perf::run::id().as_deref(),
        &run.artifacts,
    );
    if let (Some(target), Some(facts)) = (value.as_object_mut(), facts.as_object()) {
        target.extend(facts.clone());
    }
    value["observations"] = serde_json::json!({ "load_jobs": load_jobs });
    if let Some(git) = value
        .pointer("/build/git_sha")
        .and_then(|value| value.as_str())
        .map(str::to_owned)
    {
        value["git"] = git.into();
        value["git_error"] = serde_json::Value::Null;
    }
    if let Err(error) = manifest::write(&path, &value) {
        diag::error!(Launch, "{error}");
    }
}

impl ManifestRuntime {
    fn observe(&mut self, state: &EngineState) {
        let spawned = state
            .frontend
            .world_scene
            .as_ref()
            .is_some_and(|s| s.spawned);
        let ingame = matches!(state.frame.screen, ui::AppScreen::InGame);
        let drawing = state.render.colour_working_set.hits > 0
            && state.render.colour_working_set.pipeline_not_ready == 0;
        let load_state = (state.session.loading_screen.is_some(), spawned, ingame);
        if self.last != Some(load_state) {
            let command_elapsed_ns = std::env::var("IW4L_BENCH_STARTED_NS")
                .ok()
                .and_then(|value| value.parse::<u128>().ok())
                .and_then(|start| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .and_then(|now| now.as_nanos().checked_sub(start))
                })
                .and_then(|elapsed| u64::try_from(elapsed).ok());
            perf::instant!("load_state", "iw4l.frame", "loading" => load_state.0 as u64,
            "spawned" => load_state.1 as u64, "ingame" => load_state.2 as u64,
            "command_elapsed_ns" => command_elapsed_ns);
            self.last = Some(load_state);
        }
        self.ready = if ingame && drawing { self.ready + 1 } else { 0 };
        if !self.playable && spawned && !load_state.0 && self.ready >= 2 {
            perf::instant!("benchmark_playable", "iw4l.frame");
            self.playable = true;
        }
    }
}
