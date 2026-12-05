use frame::{AppScreen, RuntimeRole};
use net::look_angles_from_degrees;
use sim::ClientAction;

use render_frontend::prepare::scene::camera::SimCamera;

pub fn arm_local_from_presented(
    frame: &mut frame::FrameState,
    net: &mut net::NetState,
    session: &crate::SessionState,
    sim_cam: &mut SimCamera,
) {
    if !frame.role.runs_client() || frame.local_spawn_armed.0 {
        return;
    }

    if !session.readiness_policy.admission_allowed {
        return;
    }
    let Some(ps) = net.presented.alive_player(net.local_present_client.0) else {
        return;
    };

    net.look_state.angles = look_angles_from_degrees(std::array::from_fn(|axis| {
        ps.viewangles[axis] - ps.delta_angles[axis]
    }));
    sim_cam.enabled = true;
    sim_cam.freeze_fly = false;

    frame.screen = AppScreen::InGame;

    diag::info!(
        Fpv,
        "spawn: presented Alive at [{:.1}, {:.1}, {:.1}] yaw={:.0} weapon={}",
        ps.origin[0],
        ps.origin[1],
        ps.origin[2],
        ps.viewangles[1],
        ps.weapon
    );
    frame.local_spawn_armed.0 = true;
}

pub fn apply_local_input_policy(
    frame: &frame::FrameState,
    net: &mut net::NetState,
    session: &crate::SessionState,
) {
    net.authority_input_gate.local_cmds_enabled = session
        .readiness_policy
        .local_input_allowed(frame.local_spawn_armed.0, net.signon.phase.is_failed());
}

pub fn guard_local_input_before_prediction(
    frame: &frame::FrameState,
    net: &mut net::NetState,
    session: &crate::SessionState,
) {
    net.authority_input_gate.local_cmds_enabled = session
        .readiness_policy
        .local_input_allowed(frame.local_spawn_armed.0, net.signon.phase.is_failed());
}

pub fn join_local_on_class_select(
    frame: &frame::FrameState,
    net: &mut net::NetState,
    session: &mut crate::SessionState,
) {
    let joining = &mut session.joining_class_select;
    if !matches!(frame.screen, AppScreen::ClassSelect) {
        *joining = false;
        return;
    }
    if frame.role == RuntimeRole::Replay {
        return;
    }
    if !session.readiness_policy.admission_allowed {
        return;
    }
    // The authority lists a client as Connecting before it joins; only a
    // later lifecycle means the join landed.
    if net
        .presented
        .snapshot()
        .and_then(|s| s.meta.for_client(net.local_present_client.0))
        .is_some_and(|meta| meta.lifecycle != sim::ClientLifecycle::Connecting)
    {
        *joining = false;
        return;
    }

    if *joining {
        return;
    }
    match net
        .action_inbox
        .push(net.local_present_client.0, ClientAction::JoinMatch)
    {
        Ok(()) => {
            *joining = true;
            diag::info!(
                Fpv,
                "class select: queued JoinMatch \
                 (meta-only; spectator pm_type is a named gap)"
            );
        }
        Err(error) => diag::warn!(Fpv, "class select: JoinMatch not queued — {error}"),
    }
}

pub fn sync_prediction_metrics_to_probe(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    session: &mut crate::SessionState,
) {
    let rev = net.client_prediction.rev();
    if rev == session.last_prediction_metrics_rev {
        return;
    }
    session.last_prediction_metrics_rev = rev;
    frame.launch_report.get_mut().prediction_metrics =
        Some(net.client_prediction.get().0.metrics().report_line());
}
