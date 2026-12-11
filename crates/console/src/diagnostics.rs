use frame::{AppScreen, FrameState};

use crate::ConsoleDomain;
use crate::debug_move::update_showpos_overlay;

fn mirror_runtime_diagnostics(
    net: &net::NetState,
    replay: &replay::ReplayState,
    console: &mut ConsoleDomain,
) {
    let net_rev = net.net_diagnostics.rev();
    if net_rev != console.last_net_diag_rev {
        console.last_net_diag_rev = net_rev;
        if let Some(msg) = net.net_diagnostics.get().line.as_ref() {
            console.line.0 = msg.clone();
        }
    }
    if replay.diagnostics.line != console.last_replay_diag_line {
        console.last_replay_diag_line = replay.diagnostics.line.clone();
        if let Some(msg) = replay.diagnostics.line.as_ref() {
            console.line.0 = msg.clone();
        }
    }
}

fn drain_pending_console_lines(
    frame: &FrameState,
    session: &mut session::SessionState,
    console: &mut ConsoleDomain,
) {
    if !session.startup_commands.lines.is_empty() && matches!(frame.screen, AppScreen::MainMenu) {
        session
            .pending_console_lines
            .0
            .append(&mut session.startup_commands.lines);
    }
    for line in session.pending_console_lines.0.drain(..) {
        console.queue.push_line(&line);
    }
}

fn finish_replay_playback(
    session: &mut session::SessionState,
    replay: &mut replay::ReplayState,
    console: &mut ConsoleDomain,
) {
    let Some(playback) = replay.playback.as_mut() else {
        return;
    };
    if !playback.ended || playback.exit_queued || playback.retain_at_end {
        return;
    }
    playback.exit_queued = true;
    if playback.quit_on_end {
        console.command_queue.push_script("quit");
        diag::info!(
            Console,
            "play: queued quit after {} ticks",
            playback.ticks()
        );
        return;
    }
    match session.session_swap_request.request_leave() {
        Ok(()) => diag::info!(
            Console,
            "demo: ended after {} ticks — disconnect to menu",
            playback.ticks()
        ),
        Err(error) => diag::info!(
            Console,
            "demo: ended after {} ticks — disconnect skipped: {error}",
            playback.ticks()
        ),
    }
}

pub(crate) fn run_showpos_overlay(
    frame: &FrameState,
    net: &net::NetState,
    ui: &mut ui::UiState,
    console: &mut ConsoleDomain,
) {
    update_showpos_overlay(frame, net, ui, console);
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit domain state references replace World lookup."
)]
pub(crate) fn run_diagnostics_mirror(
    frame: &mut FrameState,
    net: &net::NetState,
    audio: &audio::AudioState,
    anim: &mut render_frontend::presentation_anim::RenderAnimState,
    render: &render_frontend::composition::RenderState,
    session: &mut session::SessionState,
    replay: &mut replay::ReplayState,
    console: &mut ConsoleDomain,
) {
    mirror_runtime_diagnostics(net, replay, console);
    drain_pending_console_lines(frame, session, console);
    crate::feature_dispatch::drive_film_render(frame, audio, anim, render, replay, console);
    finish_replay_playback(session, replay, console);
}
