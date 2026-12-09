use frame::{FrameState, RuntimeRole};
use net::{AUTHORITY_MS, NetState, ReceivedTick, ServerTime};

use crate::clip::ClipRing;
use crate::session::{Playback, Recording};

#[derive(Default)]
pub struct PendingReplayArm {
    pub playback: Option<Playback>,
    pub quit_on_end: bool,
    pub control: Option<PlaybackControl>,
    pub in_place: bool,
}

#[derive(Default)]
pub struct ReplaySession(pub Option<Recording>);

#[derive(Default)]
pub struct ReplayDiagnostics {
    pub line: Option<String>,
}

#[derive(Clone, Copy, Debug)]
pub struct PlaybackControl {
    pub paused: bool,
    pub rate: f32,
    pub steps: u32,
    pub stop_at: Option<u64>,
}

impl Default for PlaybackControl {
    fn default() -> Self {
        Self {
            paused: false,
            rate: 1.0,
            steps: 0,
            stop_at: None,
        }
    }
}

pub struct ReplayPlayback {
    playback: Playback,
    pub control: PlaybackControl,
    acc_ms: f32,
    presented_once: bool,
    paused_last_pump: bool,
    initial_ticks: u64,
    pub ended: bool,
    pub retain_at_end: bool,

    pub quit_on_end: bool,
    pub exit_queued: bool,
}

impl ReplayPlayback {
    pub fn new(playback: Playback) -> Self {
        let initial_ticks = playback.ticks();
        Self {
            playback,
            control: PlaybackControl::default(),
            acc_ms: AUTHORITY_MS as f32,
            presented_once: false,
            paused_last_pump: false,
            initial_ticks,
            ended: false,
            retain_at_end: false,
            quit_on_end: true,
            exit_queued: false,
        }
    }

    pub fn with_quit_on_end(mut self, quit_on_end: bool) -> Self {
        self.quit_on_end = quit_on_end;
        self
    }

    pub fn step(&mut self) {
        self.control.paused = true;
        self.control.stop_at = None;
        self.control.steps = self.control.steps.saturating_add(1);
        self.quit_on_end = false;
    }

    pub fn ticks(&self) -> u64 {
        self.playback.ticks()
    }

    pub fn presented_frame(&self) -> f64 {
        let ticks = self.ticks();
        if self.control.paused || self.ended || ticks <= self.initial_ticks.saturating_add(1) {
            ticks.saturating_sub(1) as f64
        } else {
            ticks.saturating_sub(2) as f64
                + (self.acc_ms / AUTHORITY_MS as f32).clamp(0.0, 1.0) as f64
        }
    }

    pub fn acc_ms(&self) -> f32 {
        self.acc_ms
    }

    pub fn path(&self) -> &std::path::Path {
        self.playback.path()
    }
}

#[derive(Default)]
pub struct ReplayState {
    pub session: ReplaySession,
    pub diagnostics: ReplayDiagnostics,
    pub pending_arm: PendingReplayArm,
    pub clip_ring: ClipRing,
    pub playback: Option<ReplayPlayback>,
    pub recording_final_killcam: bool,
}

impl ReplayState {
    pub fn enter_absent_scope(&mut self, frame: &FrameState) {
        if frame
            .lifecycle_events
            .scope
            .latest()
            .is_some_and(|transition| {
                transition.exited.is_some()
                    && transition.entered == Some(frame::MatchScope::Absent)
            })
        {
            self.pending_arm = PendingReplayArm::default();
        }
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        retiring.hand_over(std::mem::take(&mut self.clip_ring));
        if let Some(playback) = self.playback.take() {
            retiring.hand_over(playback);
        }
    }
}

pub fn pre_update_sync_theater(
    frame: &mut FrameState,
    session: &session::SessionState,
    replay: &mut ReplayState,
) {
    if !frame.in_match() {
        return;
    }
    if session.session_swap_request.is_pending() {
        return;
    }
    if frame.role != RuntimeRole::Replay {
        return;
    }
    if replay.pending_arm.playback.is_none() {
        return;
    }
    // The new playback is armed only after the timeline restart has retired
    // the old ticks; arming in the same frame would feed its first snapshot
    // into state that is about to be dropped.
    if replay.pending_arm.in_place {
        replay.pending_arm.in_place = false;
        frame
            .lifecycle_requests
            .request_timeline(frame::Timeline::Live);
        return;
    }
    let Some(playback) = replay.pending_arm.playback.take() else {
        return;
    };
    replay.pending_arm.in_place = false;
    let quit_on_end = replay.pending_arm.quit_on_end;
    let mut playback = ReplayPlayback::new(playback).with_quit_on_end(quit_on_end);
    playback.control = replay
        .pending_arm
        .control
        .take()
        .unwrap_or_else(PlaybackControl::default);
    replay.playback = Some(playback);
    perf::instant!("theater", "iw4l.sim", |ctx| {
        let (present, quit_on_end, runs_authority): (i64, Option<i64>, Option<i64>) = (
            1,
            Some(i64::from(quit_on_end)),
            Some(i64::from(frame.role.runs_authority())),
        );
        ctx.arg("present", present);
        ctx.arg("quit_on_end", quit_on_end);
        ctx.arg("runs_authority", runs_authority);
    });
}

fn render_pov_override() -> Option<u32> {
    static POV: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *POV.get_or_init(|| {
        std::env::var("IW4L_RENDER_POV")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
    })
}

pub fn pre_update_pump_playback(
    frame: &FrameState,
    net: &mut NetState,
    replay: &mut ReplayState,
) {
    if !frame.in_match() {
        return;
    }
    if frame.role == RuntimeRole::Replay
        && replay.playback.is_some()
        && let Some(pov) = render_pov_override()
    {
        net.local_present_client.0 = sim::ClientId(pov);
    }
    let Some(session) = replay.playback.as_mut() else {
        return;
    };
    if session.ended {
        return;
    }
    if net.authority_load_hold.0 {
        return;
    }
    let slot = AUTHORITY_MS as f32;
    if session.paused_last_pump && !session.control.paused {
        session.acc_ms = slot;
    }
    let rate = session.control.rate;
    if !session.control.paused && rate.is_finite() && (0.05..=16.0).contains(&rate) {
        session.acc_ms += frame.time.delta_secs() * 1000.0 * rate;
    }
    let mut budget = 256;
    while budget > 0
        && session
            .control
            .stop_at
            .is_none_or(|end| session.ticks() < end)
        && (!session.presented_once
            || session.control.steps > 0
            || (!session.control.paused && session.acc_ms >= slot))
    {
        budget -= 1;
        if !session.presented_once && session.control.paused && session.control.steps == 0 {
            session.acc_ms = 0.0;
        } else if session.control.steps > 0 {
            session.control.steps -= 1;
            session.acc_ms = 0.0;
        } else {
            session.acc_ms -= slot;
        }
        match session.playback.next_tick() {
            Ok(Some(played)) => {
                session.presented_once = true;
                net.authority_clock.tick = played.snapshot.tick.0;
                net.authority_clock.time_ms = ServerTime::from_tick(played.snapshot.tick).ms();
                // What this frame is about to present. Two runs of the same
                // clip at different frame rates land on different frame
                // indices, so wall time cannot pair their frames and the demo
                // state can.
                perf::frames::set_replay_tick(u64::from(played.snapshot.tick.0));
                net.received_ticks.0.push_back(ReceivedTick {
                    snapshot: played.snapshot,
                    frame: played.frame,
                });
            }
            Ok(None) => {
                session.ended = true;
                diag::info!(
                    Net,
                    "play: ended after {} ticks ({})",
                    session.playback.ticks(),
                    session.playback.path().display()
                );
                break;
            }
            Err(error) => {
                session.ended = true;
                let line = format!("play: {error}");
                diag::warn!(Net, "{line}");
                break;
            }
        }
    }
    if session
        .control
        .stop_at
        .is_some_and(|end| session.ticks() >= end)
    {
        session.control.paused = true;
        session.acc_ms = 0.0;
    }
    session.paused_last_pump = session.control.paused;
    net.client_clock.accumulator_ms = if session.control.paused || session.ended {
        slot
    } else {
        session.acc_ms.min(slot)
    };
}

pub fn pre_update_record_received_ticks(
    frame: &FrameState,
    net: &NetState,
    replay: &mut ReplayState,
) {
    if !frame.in_match() || frame.role == RuntimeRole::Dedicated {
        return;
    }
    for tick in &net.received_ticks.0 {
        if let Err(error) = replay.clip_ring.push_frame(&tick.snapshot, &tick.frame) {
            diag::warn!(Net, "clip: failed to retain tick: {error}");
        }
        if frame.role != RuntimeRole::Replay {
            let in_final_killcam = tick
                .snapshot
                .meta
                .clients
                .iter()
                .any(|(_, m)| m.killcam_hud.is_some_and(|k| k.final_kill));
            if let Some(recording) = replay.session.0.as_ref() {
                let log_stdout =
                    std::env::var_os("IW4L_BOT_INPUT_LOG").is_some_and(|v| !v.is_empty());
                if recording.ticks() == 0 {
                    diag::info!(Net, "record: first_tick={}", tick.snapshot.tick.0);
                    if log_stdout {
                        eprintln!("ARENA_RECORD_FIRST_TICK {}", tick.snapshot.tick.0);
                    }
                }
                if in_final_killcam && !replay.recording_final_killcam {
                    diag::info!(
                        Net,
                        "record: final_killcam_start tick={}",
                        tick.snapshot.tick.0
                    );
                    if log_stdout {
                        eprintln!("ARENA_FINAL_KILLCAM_START {}", tick.snapshot.tick.0);
                    }
                } else if !in_final_killcam && replay.recording_final_killcam {
                    diag::info!(
                        Net,
                        "record: final_killcam_end tick={}",
                        tick.snapshot.tick.0
                    );
                    if log_stdout {
                        eprintln!("ARENA_FINAL_KILLCAM_END {}", tick.snapshot.tick.0);
                    }
                }
            }
            replay.recording_final_killcam = in_final_killcam;
            record_snapshot(
                &mut replay.session,
                &tick.snapshot,
                Some(&tick.frame),
                &mut replay.diagnostics,
            );
        }
    }
}

pub fn fixed_record_server_tick(
    frame: &FrameState,
    net: &NetState,
    replay: &mut ReplayState,
) {
    if !(frame.role.runs_authority() || frame.role == RuntimeRole::Replay)
        || !frame.in_match()
        || !net::authority_should_tick(frame, net)
    {
        return;
    }
    let Some(tick) = net.server_tick.0.as_ref() else {
        return;
    };
    if frame.role != RuntimeRole::Dedicated {
        return;
    }
    let mut final_killcam_snapshot = None;
    let final_viewers: Vec<_> = net
        .active_killcams
        .viewers()
        .into_iter()
        .filter(|viewer| {
            net.active_killcams
                .get(*viewer)
                .is_some_and(|session| session.final_kill)
        })
        .collect();
    if let Some(&first_viewer) = final_viewers.first() {
        let now_ms = net.authority_clock.time_ms;
        let mut snap = net::policy::seat::snapshot_for_viewer(
            &net.frame_archive,
            &net.active_killcams,
            &tick.snapshot,
            first_viewer,
            now_ms,
        );
        let first_ps = snap
            .players
            .iter()
            .find(|(id, _)| *id == first_viewer)
            .map(|(_, ps)| *ps);
        let first_hud = snap
            .meta
            .for_client(first_viewer)
            .map(|m| (m.killcam_hud, m.hud_current.clone(), m.hud_archival.clone()));
        for record in &mut snap.meta.entity_events {
            record.audience = sim::EventAudience::All;
        }
        for &viewer in &final_viewers[1..] {
            let applied = net.active_killcams.get(viewer).and_then(|session| {
                net::policy::seat::sample_killcam_seat(
                    &net.frame_archive,
                    &tick.snapshot,
                    viewer,
                    session,
                    now_ms,
                )
                .map(|s| s.player_state)
            });
            if let Some(ps) = applied.or(first_ps) {
                if let Some((_, slot)) = snap.players.iter_mut().find(|(id, _)| *id == viewer) {
                    *slot = ps;
                } else {
                    snap.players.push((viewer, ps));
                }
            }
            if let Some((killcam_hud, hud_current, hud_archival)) = first_hud.as_ref()
                && let Some((_, meta)) = snap.meta.clients.iter_mut().find(|(id, _)| *id == viewer)
            {
                meta.killcam_hud = *killcam_hud;
                meta.hud_current = hud_current.clone();
                meta.hud_archival = hud_archival.clone();
            }
        }
        final_killcam_snapshot = Some(snap);
    }
    let in_final_killcam = final_killcam_snapshot.is_some();
    let snap = final_killcam_snapshot.as_ref().unwrap_or(&tick.snapshot);
    if let Some(recording) = replay.session.0.as_ref() {
        let log_stdout = std::env::var_os("IW4L_BOT_INPUT_LOG").is_some_and(|v| !v.is_empty());
        if recording.ticks() == 0 {
            diag::info!(Net, "record: first_tick={}", snap.tick.0);
            if log_stdout {
                eprintln!("ARENA_RECORD_FIRST_TICK {}", snap.tick.0);
            }
        }
        if in_final_killcam && !replay.recording_final_killcam {
            diag::info!(Net, "record: final_killcam_start tick={}", snap.tick.0);
            if log_stdout {
                eprintln!("ARENA_FINAL_KILLCAM_START {}", snap.tick.0);
            }
        } else if !in_final_killcam && replay.recording_final_killcam {
            diag::info!(Net, "record: final_killcam_end tick={}", snap.tick.0);
            if log_stdout {
                eprintln!("ARENA_FINAL_KILLCAM_END {}", snap.tick.0);
            }
        }
    }
    replay.recording_final_killcam = in_final_killcam;
    if let Err(error) = replay.clip_ring.push(snap) {
        diag::warn!(Net, "clip: failed to retain tick: {error}");
    }
    record_snapshot(&mut replay.session, snap, None, &mut replay.diagnostics);
}

fn record_snapshot(
    session: &mut ReplaySession,
    snapshot: &sim::Snapshot,
    frame: Option<&net::Frame>,
    diag: &mut ReplayDiagnostics,
) {
    let Some(recording) = session.0.as_mut() else {
        return;
    };
    let result = match frame {
        Some(frame) => recording.record_frame(snapshot, frame),
        None => recording.record(snapshot),
    };
    if let Err(error) = result {
        let line = format!("record: write failed, recording stopped: {error}");
        diag::info!(Net, "{line}");
        diag.line = Some(line);
        session.0 = None;
    }
}
