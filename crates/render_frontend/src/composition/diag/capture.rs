use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use frame::{AppScreen, FrameState};
use render_frontend::RenderFrontendState;

use crate::composition::RenderState;
use render_gpu::{NativeCaptureRequests, RgbaFrame};

pub const CAPTURE_SETTLE_FRAMES: u32 = 30;

pub const CAPTURE_WAIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(180);

/// How long a scenario exit waits for a screenshot still being written. The
/// process exit kills I/O workers, so the file must be finished first.
const CAPTURE_DRAIN_LIMIT: std::time::Duration = std::time::Duration::from_secs(20);

const USER_QUIT_DRAIN_LIMIT: std::time::Duration = std::time::Duration::from_millis(100);

static EXIT_DRAIN_BUDGET_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(CAPTURE_DRAIN_LIMIT.as_millis() as u64);

fn exit_drain_budget() -> std::time::Duration {
    std::time::Duration::from_millis(
        EXIT_DRAIN_BUDGET_MS.load(std::sync::atomic::Ordering::Relaxed),
    )
}

pub fn exit_is_user_quit() {
    EXIT_DRAIN_BUDGET_MS.fetch_min(
        USER_QUIT_DRAIN_LIMIT.as_millis() as u64,
        std::sync::atomic::Ordering::Relaxed,
    );
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptureRequest {
    pub path: PathBuf,

    pub exit_after_capture: bool,

    /// Capture whatever is on screen, the loading screen too.
    pub any_screen: bool,
}

impl CaptureRequest {
    pub fn from_env() -> Option<CaptureRequest> {
        let path = std::env::var_os("IW4L_SCREENSHOT")?;
        Some(CaptureRequest {
            path: PathBuf::from(path),
            exit_after_capture: frame::visual_golden::tick_limit().is_some(),
            any_screen: false,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaptureFrameFacts {
    pub screen: AppScreen,

    pub loading_overlay: bool,

    pub has_world: bool,

    pub submitted_batches: u32,

    pub g0_world: u32,
    pub pipeline_not_ready: u32,
    pub shader_decode_errors: Option<u32>,
}

impl CaptureFrameFacts {
    pub fn content_up(self) -> bool {
        self.obstruction().is_none()
    }

    pub fn world_submitted(self) -> bool {
        self.submitted_batches > 0 || self.g0_world > 0
    }

    fn obstruction(self) -> Option<CaptureWait> {
        if self.screen == AppScreen::Loading {
            return Some(CaptureWait::MatchLoading);
        }
        if self.loading_overlay {
            return Some(CaptureWait::LoadingOverlayUp);
        }

        if self.has_world && !self.world_submitted() {
            return Some(CaptureWait::WorldNotSubmitted);
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureWait {
    MatchLoading,

    LoadingOverlayUp,

    WorldNotSubmitted,

    Settling { frames_left: u32 },
}

impl CaptureWait {
    pub fn label(self) -> String {
        match self {
            CaptureWait::MatchLoading => "match still loading".to_owned(),
            CaptureWait::LoadingOverlayUp => "loading overlay still drawn".to_owned(),
            CaptureWait::WorldNotSubmitted => "world handed over, no batch submitted".to_owned(),
            CaptureWait::Settling { frames_left } => {
                format!("settling ({frames_left} frames left)")
            }
        }
    }
}

pub fn capture_wait(facts: CaptureFrameFacts, settled_frames: u32) -> Option<CaptureWait> {
    facts.obstruction().or_else(|| {
        (settled_frames < CAPTURE_SETTLE_FRAMES).then(|| CaptureWait::Settling {
            frames_left: CAPTURE_SETTLE_FRAMES - settled_frames,
        })
    })
}

#[derive(Clone, Debug)]
struct PendingCapture {
    request: CaptureRequest,
    waited_frames: u32,
    queued_at: std::time::Instant,

    reported: Option<std::mem::Discriminant<CaptureWait>>,
}

impl PendingCapture {
    fn should_report(&mut self, wait: CaptureWait) -> bool {
        let kind = std::mem::discriminant(&wait);
        let fresh = self.reported != Some(kind);
        self.reported = Some(kind);
        fresh
    }
}

/// One finished write, as the worker that did it saw it.
struct CaptureWrite {
    path: PathBuf,
    error: Option<String>,
}

/// Writes finished since the last frame looked. An `Arc` rather than a
/// channel because the only thing crossing back is a handful of completions a
/// frame, and the queue drains whatever is there.
type CaptureWrites = Arc<Mutex<Vec<CaptureWrite>>>;

/// Encodes and writes handed to a worker and not finished, process-wide.
///
/// The process-exit fallback waits for writes even without another frame.
static WRITES_IN_FLIGHT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Wait for the encodes still running, however the process is leaving.
///
/// Armed once, the first time a readback is handed over. Bounded: a stuck
/// write costs the exit a few seconds rather than hanging it, and the file it
/// was writing is then incomplete — which the queue's own report says.
#[cfg(unix)]
fn arm_write_drain_at_exit() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static ARMED: AtomicBool = AtomicBool::new(false);
    if ARMED.swap(true, Ordering::SeqCst) {
        return;
    }
    diag::exit::at_exit(|| {
        let until = std::time::Instant::now() + exit_drain_budget();
        while WRITES_IN_FLIGHT.load(Ordering::Relaxed) > 0 && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    });
}

#[cfg(not(unix))]
fn arm_write_drain_at_exit() {}

#[derive(Default)]
pub struct CaptureQueue {
    incoming: VecDeque<PendingCapture>,
    pending_paths: Vec<PathBuf>,
    settled: bool,
    writing: usize,
    exit_when_drained: bool,
}

impl CaptureQueue {
    pub fn push(&mut self, request: CaptureRequest) {
        self.exit_when_drained |= request.exit_after_capture;
        self.incoming.push_back(PendingCapture {
            request,
            waited_frames: 0,
            queued_at: std::time::Instant::now(),
            reported: None,
        });
    }

    pub fn pending(&self) -> usize {
        self.pending_paths.len() + self.incoming.len()
    }

    pub fn pending_paths(&self) -> Vec<PathBuf> {
        self.pending_paths
            .iter()
            .cloned()
            .chain(self.incoming.iter().map(|p| p.request.path.clone()))
            .collect()
    }

    pub fn exit_after_drained(&mut self) -> bool {
        if self.pending() == 0 && self.writing == 0 {
            return false;
        }
        self.exit_when_drained = true;
        true
    }

    pub fn settled(&self) -> bool {
        self.settled
    }

    pub fn owed_at_exit(&self) -> (usize, usize) {
        (self.pending(), self.writing)
    }

    fn publish(&mut self, state: &CaptureState) {
        self.pending_paths.clear();
        self.pending_paths
            .extend(state.pending.iter().map(|p| p.request.path.clone()));
        self.settled = state.settled_frames >= CAPTURE_SETTLE_FRAMES;
        self.writing = state.writing;
    }
}

#[derive(Default)]
struct CaptureState {
    pending: VecDeque<PendingCapture>,
    settled_frames: u32,
    writing: usize,
    write_completed: bool,
    exit_when_drained: bool,
    writes: CaptureWrites,
}

impl CaptureState {
    fn accept(&mut self, queue: &mut CaptureQueue) {
        self.pending.append(&mut queue.incoming);
        self.exit_when_drained |= std::mem::take(&mut queue.exit_when_drained);
    }

    /// Book every write a worker finished since the last look.
    fn collect_writes(&mut self) {
        let finished = std::mem::take(
            &mut *self
                .writes
                .lock()
                .unwrap_or_else(|poison| poison.into_inner()),
        );
        for write in finished {
            self.writing = self.writing.saturating_sub(1);
            self.write_completed = true;
            match write.error {
                Some(error) => diag::error!(
                    Launch,
                    "screenshot: {} was not written: {error}",
                    write.path.display()
                ),
                None => diag::info!(Launch, "screenshot: wrote {}", write.path.display()),
            }
        }
    }
}

/// Encode and write one readback. Runs on an I/O worker, never on the frame.
///
/// The alpha channel carries brightness when HDR is on, so it is dropped
/// rather than saved as opacity.
fn write_capture(path: &Path, frame: RgbaFrame) -> Result<(), String> {
    let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.pixels)
        .ok_or("invalid RGBA readback")?;
    image::DynamicImage::ImageRgba8(image)
        .into_rgb8()
        .save(path)
        .map_err(|error| error.to_string())
}

fn capture_readiness(
    frame: &FrameState,
    frontend: &RenderFrontendState,
    render: &RenderState,
    loading_overlay: bool,
) -> (CaptureFrameFacts, bool) {
    let stats = &frontend.dpvs_frame_visibility;
    let working = &render.colour_working_set;
    let submitted_batches = stats.submitted_batches;
    let g0_world = stats.g0_world_n;
    let facts = CaptureFrameFacts {
        screen: frame.screen,
        loading_overlay,
        has_world: frame.in_match(),
        submitted_batches,
        g0_world,
        pipeline_not_ready: working.pipeline_not_ready,
        shader_decode_errors: frontend.material_generation.shader_decode_errors,
    };
    let pipelines_ready = !facts.has_world || (working.hits > 0 && working.pipeline_not_ready == 0);
    (facts, pipelines_ready)
}

#[derive(Default)]
struct GoldenHealth {
    visible_frames: u64,
    pipeline_not_ready: u32,
    decode_errors: Option<u32>,
    unknown_decode: bool,
}
impl GoldenHealth {
    fn observe(&mut self, facts: CaptureFrameFacts) {
        if !facts.has_world || !facts.content_up() {
            return;
        }
        self.visible_frames += 1;
        self.pipeline_not_ready = self.pipeline_not_ready.max(facts.pipeline_not_ready);
        match facts.shader_decode_errors {
            Some(errors) => self.decode_errors = Some(self.decode_errors.unwrap_or(0).max(errors)),
            None => self.unknown_decode = true,
        }
    }
    fn report(&self) {
        let decode = self
            .decode_errors
            .filter(|_| !self.unknown_decode)
            .map_or_else(|| "unknown".into(), |n| n.to_string());
        diag::info!(
            Launch,
            "visual-golden summary: visible_frames={} pipeline_not_ready={} decode_errors={decode}",
            self.visible_frames,
            self.pipeline_not_ready
        );
    }
}

#[derive(Default)]
pub struct CaptureRuntime {
    enabled: bool,
    golden: Option<GoldenHealth>,
    state: CaptureState,
}

impl CaptureRuntime {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            golden: std::env::var_os("IW4L_VISUAL_GOLDEN")
                .is_some_and(|v| v == "1")
                .then(GoldenHealth::default),
            ..Default::default()
        }
    }

    pub fn update(
        &mut self,
        frame: &FrameState,
        frontend: &RenderFrontendState,
        render: &mut RenderState,
        loading_overlay: bool,
        authority_tick: u32,
    ) {
        if !self.enabled {
            return;
        }
        let requests = render.capture_requests.clone();
        let (facts, pipelines_ready) = capture_readiness(frame, frontend, render, loading_overlay);
        if let Some(golden) = &mut self.golden {
            golden.observe(facts);
        }
        let state = &mut self.state;
        state.accept(&mut render.capture_queue);
        let tick_ready =
            frame::visual_golden::tick_limit().is_none_or(|tick| authority_tick == tick);
        state.settled_frames = if facts.content_up() && pipelines_ready && tick_ready {
            state.settled_frames.saturating_add(1)
        } else {
            0
        };
        state.collect_writes();
        take_ready_capture(&requests, state, facts);
        perf::frames::screenshot(!state.pending.is_empty() || state.writing > 0);

        let exit = if state.write_completed {
            state.write_completed = false;
            false
        } else {
            state.exit_when_drained && state.pending.is_empty() && state.writing == 0
        };
        render.capture_queue.publish(state);
        if exit {
            frame.exit.request(0);
        }
    }

    pub fn shutdown(&mut self, render: &mut RenderState) {
        if !self.enabled {
            return;
        }
        if let Some(golden) = self.golden.take() {
            golden.report();
        }
        self.state.accept(&mut render.capture_queue);
        self.state.collect_writes();
        report_unwritten_captures(&mut self.state);
        render.capture_queue.publish(&self.state);
    }
}

fn take_ready_capture(
    requests: &NativeCaptureRequests,
    queue: &mut CaptureState,
    facts: CaptureFrameFacts,
) {
    let settled_frames = queue.settled_frames;
    let Some(front) = queue.pending.front_mut() else {
        return;
    };
    front.waited_frames = front.waited_frames.saturating_add(1);
    let waited = front.waited_frames;

    let wait = (!front.request.any_screen)
        .then(|| capture_wait(facts, settled_frames))
        .flatten();
    match wait {
        Some(wait) => {
            if front.queued_at.elapsed() >= CAPTURE_WAIT_LIMIT {
                let failed = queue.pending.pop_front().expect("front exists");
                diag::error!(
                    Launch,
                    "screenshot: gave up on {} after {} frames — {}",
                    failed.request.path.display(),
                    waited,
                    wait.label()
                );
                return;
            }

            if front.should_report(wait) {
                diag::info!(
                    Launch,
                    "screenshot: holding {} — {}",
                    front.request.path.display(),
                    wait.label()
                );
            }
        }
        None => {
            let ready = queue.pending.pop_front().expect("front exists");
            let path = ready.request.path.clone();
            diag::info!(
                Launch,
                "screenshot: writing {} (screen {:?}, world batches {}, g0_world {}, settled {} frames, \
                 queued {} frames ago)",
                path.display(),
                facts.screen,
                facts.submitted_batches,
                facts.g0_world,
                settled_frames,
                waited
            );
            if facts.has_world && !ready.request.any_screen {
                diag::info!(
                    Launch,
                    "visual-golden: path={} pipeline_not_ready={} decode_errors={}",
                    path.display(),
                    facts.pipeline_not_ready,
                    facts
                        .shader_decode_errors
                        .map_or_else(|| "unknown".into(), |n| n.to_string())
                );
            }
            queue.writing += 1;
            arm_write_drain_at_exit();
            let writes = queue.writes.clone();
            requests.enqueue(move |result| {
                perf::instant!("screenshot", "iw4l.frame");
                WRITES_IN_FLIGHT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                frame::workers::spawn_io(move || {
                    let error = result.and_then(|image| write_capture(&path, image)).err();
                    writes
                        .lock()
                        .unwrap_or_else(|poison| poison.into_inner())
                        .push(CaptureWrite { path, error });
                    WRITES_IN_FLIGHT.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                });
            });
        }
    }
}

/// Finish what is still in flight before the process leaves, and say what
/// could not be finished.
///
/// A worker mid-encode is simply gone once the process exits, and the file it
/// was writing is absent or half a PNG. So the exit waits for the workers it
/// started — bounded, because a stuck write must cost seconds and a log line,
/// not the run. The same wait is armed on `atexit`, for the exits that leave
/// without another frame.
fn report_unwritten_captures(queue: &mut CaptureState) {
    let budget = exit_drain_budget();
    let until = std::time::Instant::now() + budget;
    while queue.writing > 0 && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(2));
        queue.collect_writes();
    }
    if queue.writing > 0 {
        diag::error!(
            Launch,
            "screenshot: {} write(s) had not finished after {}ms — the files they were encoding are incomplete",
            queue.writing,
            budget.as_millis(),
        );
    }
    for pending in &queue.pending {
        diag::error!(
            Launch,
            "screenshot: {} was never written — process exiting with the request queued",
            pending.request.path.display()
        );
    }
}
