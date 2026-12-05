use frame::{
    AppScreen, ClassSelectHandoff, FrameState, MapLoadApproved, MatchKey, RuntimeRole,
    TeardownReason,
};
use net::{NetState, PresentedSnapshot};

#[derive(Default, Debug)]
pub struct TeardownRequest(pub Option<TeardownReason>);

#[derive(Clone, Copy, Debug, Default)]
pub struct LiveWorldIdentity {
    pub match_key: MatchKey,
}

#[derive(Debug, Default)]
pub struct SessionSwapRequest {
    pending: Option<PendingSessionSwap>,
    completed: Option<SessionSwapResult>,
    checkpoint: Option<sim::CampaignCheckpointLoad>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSwapTarget {
    Zone {
        zone: String,
        profile: Option<asset_core::RuntimeProfile>,
        dvars: Vec<(String, String)>,
    },

    Demo {
        name: String,
        zone: String,
        quit_on_end: bool,
    },

    Menu {
        leave_session: bool,
    },
}

#[derive(Debug)]
struct PendingSessionSwap {
    target: SessionSwapTarget,
    phase: SessionSwapPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionSwapPhase {
    Requested,
    WaitingForTeardown,
    WaitingForInstall,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionSwapResult {
    Installed { zone: String },
    Menu,
    Failed { zone: String, error: String },
}

impl SessionSwapRequest {
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn load_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| {
            pending.phase == SessionSwapPhase::WaitingForInstall
                && !matches!(pending.target, SessionSwapTarget::Menu { .. })
        })
    }

    pub(crate) fn can_install(&self) -> bool {
        self.pending.is_none() || self.load_pending()
    }

    pub fn request_zone(&mut self, zone: String) -> Result<(), String> {
        self.begin(SessionSwapTarget::Zone {
            zone,
            profile: None,
            dvars: Vec::new(),
        })
    }

    pub fn request_campaign_zone(&mut self, zone: String) -> Result<(), String> {
        self.request_campaign_with_dvars(zone, Vec::new())
    }

    pub fn request_campaign_with_dvars(
        &mut self,
        zone: String,
        dvars: Vec<(String, String)>,
    ) -> Result<(), String> {
        self.begin(SessionSwapTarget::Zone {
            zone,
            profile: Some(asset_core::RuntimeProfile::Campaign),
            dvars,
        })
    }

    pub(crate) fn campaign_dvars(&self) -> &[(String, String)] {
        match self.pending.as_ref().map(|pending| &pending.target) {
            Some(SessionSwapTarget::Zone {
                profile: Some(asset_core::RuntimeProfile::Campaign),
                dvars,
                ..
            }) => dvars,
            _ => &[],
        }
    }

    pub fn request_campaign_checkpoint(
        &mut self,
        zone: String,
        checkpoint: sim::CampaignCheckpointLoad,
    ) -> Result<(), String> {
        self.request_campaign_zone(zone)?;
        self.checkpoint = Some(checkpoint);
        Ok(())
    }

    pub(crate) fn campaign_checkpoint(&self) -> Option<&sim::CampaignCheckpointLoad> {
        self.pending
            .as_ref()
            .filter(|pending| matches!(pending.target, SessionSwapTarget::Zone { .. }))?;
        self.checkpoint.as_ref()
    }

    pub fn request_demo(
        &mut self,
        name: String,
        zone: String,
        quit_on_end: bool,
    ) -> Result<(), String> {
        self.begin(SessionSwapTarget::Demo {
            name,
            zone,
            quit_on_end,
        })
    }

    pub fn request_menu(&mut self) -> Result<(), String> {
        self.request_return(false)
    }

    pub fn request_leave(&mut self) -> Result<(), String> {
        self.request_return(true)
    }

    fn request_return(&mut self, leave_session: bool) -> Result<(), String> {
        self.checkpoint = None;
        let Some(pending) = self.pending.as_mut() else {
            return self.begin(SessionSwapTarget::Menu { leave_session });
        };
        let verb = if leave_session {
            "disconnect"
        } else {
            "match end"
        };
        match &mut pending.target {
            SessionSwapTarget::Menu {
                leave_session: already,
            } => {
                *already = *already || leave_session;
                Ok(())
            }
            SessionSwapTarget::Zone { zone, .. } => {
                diag::info!(
                    Sim,
                    "session: {verb} superseded in-flight map `{zone}` → menu"
                );
                pending.target = SessionSwapTarget::Menu { leave_session };
                Ok(())
            }
            SessionSwapTarget::Demo { name, .. } => {
                diag::info!(
                    Sim,
                    "session: {verb} superseded in-flight demo `{name}` → menu"
                );
                pending.target = SessionSwapTarget::Menu { leave_session };
                Ok(())
            }
        }
    }

    fn begin(&mut self, target: SessionSwapTarget) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("session swap already in progress".into());
        }
        self.completed = None;
        self.checkpoint = None;
        let target_s = match &target {
            SessionSwapTarget::Zone { zone, .. } => format!("zone:{zone}"),
            SessionSwapTarget::Demo { name, .. } => format!("demo:{name}"),
            SessionSwapTarget::Menu {
                leave_session: true,
            } => "leave".into(),
            SessionSwapTarget::Menu { .. } => "menu".into(),
        };
        self.pending = Some(PendingSessionSwap {
            target,
            phase: SessionSwapPhase::Requested,
        });
        perf::instant!("swap", "iw4l.sim", |ctx| {
            let (phase, target): (&str, &str) = ("requested", &target_s);
            ctx.arg("phase", phase);
            ctx.arg("target", target);
        });
        Ok(())
    }

    pub fn take_completed(&mut self) -> Option<SessionSwapResult> {
        self.completed.take()
    }
}

pub(crate) fn release_match(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &mut crate::SessionState,
) {
    let Some(reason) = session.scope_control.take_teardown() else {
        return;
    };

    if let Some(bridge) = net.master_bridge.as_ref() {
        bridge.set_installed_match(None);
    }

    frame.screen = AppScreen::MainMenu;
    frame.class_select_handoff = ClassSelectHandoff::default();
    net.authority_load_hold.0 = true;

    if let Some(identity) = frame.launch_identity.as_mut() {
        identity.get_mut().zone.clear();
    }

    perf::instant!("match_torn", "iw4l.sim", |ctx| {
        let reason: &str = reason.label();
        ctx.arg("reason", reason);
    });
    diag::lifecycle_boundary(
        "local_session_revoked",
        &format!(" reason={}", reason.label()),
    );
    frame.retiring.mark_teardown();
}

pub(crate) fn stamp_loaded_zone(frame: &mut FrameState, session: &mut crate::SessionState) {
    let serial = frame.installed_match_serial;
    if serial == session.last_stamped_installed_serial {
        return;
    }
    let Some(zone) = frame.installed_match.as_ref().map(|fact| fact.zone.clone()) else {
        return;
    };
    session.last_stamped_installed_serial = serial;
    if let Some(identity) = frame.launch_identity.as_mut() {
        identity.get_mut().zone = zone;
    }
}

fn stamp_role(frame: &mut FrameState, next: RuntimeRole) {
    frame.role = next;
    if let Some(identity) = frame.launch_identity.as_mut() {
        identity.get_mut().role_label = format!("{next:?}");
    }
}

fn teardown_reason_for(target: &SessionSwapTarget) -> TeardownReason {
    match target {
        SessionSwapTarget::Menu {
            leave_session: true,
        } => TeardownReason::Disconnect,
        SessionSwapTarget::Menu { .. } => TeardownReason::MatchEnded,
        SessionSwapTarget::Zone { .. } | SessionSwapTarget::Demo { .. } => TeardownReason::Replaced,
    }
}

fn match_key_for_swap(bridge: Option<&net::MasterBridge>) -> MatchKey {
    bridge
        .filter(|bridge| bridge.state().in_match())
        .map_or(MatchKey::NONE, |bridge| {
            bridge.state().identity().match_key()
        })
}

fn occupy_swap(
    frame: &mut FrameState,
    net: &mut NetState,
    pending: &mut PendingSessionSwap,
) -> Option<SessionSwapResult> {
    let bridge = net.master_bridge.as_ref();
    match &pending.target {
        SessionSwapTarget::Menu { leave_session } => {
            stamp_role(frame, RuntimeRole::Listen);

            if *leave_session
                && bridge.is_some()
                && net.pending_master_menu_action.0.is_none()
            {
                net.pending_master_menu_action.0 = Some(net::MasterMenuAction::LeaveLobby);
            }
            Some(SessionSwapResult::Menu)
        }
        SessionSwapTarget::Zone { zone, profile, .. } => {
            let keep_client = frame.role == RuntimeRole::Client;
            stamp_role(
                frame,
                if keep_client {
                    RuntimeRole::Client
                } else {
                    RuntimeRole::Listen
                },
            );
            frame
                .map_load_approved
                .write(MapLoadApproved::wrap(frame::MapLoadApprovedValue {
                    match_key: match_key_for_swap(bridge),
                    zone: zone.clone(),
                    profile: *profile,
                }));
            pending.phase = SessionSwapPhase::WaitingForInstall;
            None
        }
        SessionSwapTarget::Demo { zone, .. } => {
            stamp_role(frame, RuntimeRole::Replay);
            frame
                .map_load_approved
                .write(MapLoadApproved::wrap(frame::MapLoadApprovedValue {
                    match_key: match_key_for_swap(bridge),
                    zone: zone.clone(),
                    profile: None,
                }));
            pending.phase = SessionSwapPhase::WaitingForInstall;
            None
        }
    }
}

pub(crate) fn run_session_swap(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &mut crate::SessionState,
) {
    let failure = frame
        .map_load_failed
        .read(&mut session.map_load_failed_cursor)
        .last()
        .filter(|_| session.session_swap_request.can_install())
        .map(|fact| (fact.zone.clone(), fact.error.clone()));
    let mut finish: Option<SessionSwapResult> = None;
    if let Some((fact_zone, fact_error)) = failure {
        session.scope_control.return_to_menu(None);
        stamp_role(frame, RuntimeRole::Listen);
        if let Some(identity) = frame.launch_identity.as_mut() {
            identity.get_mut().zone.clear();
        }
        let error = fact_error.chars().take(420).collect::<String>();
        let details = if fact_error.chars().count() > 420 {
            format!("{error}…\nSee the log for details.")
        } else {
            error
        };
        frame.ui_menu_dvars.set(
            "ui_map_error_reason",
            format!("Could not load map '{}'.\n\n{details}", fact_zone),
        );
        frame.ui_menu_dvars.set("ui_map_error", "1");
        diag::warn!(
            Sim,
            "session: map `{}` failed: {} — returned to menu",
            fact_zone,
            fact_error
        );
        finish = Some(SessionSwapResult::Failed {
            zone: fact_zone,
            error: fact_error,
        });
    } else if let Some(pending) = session.session_swap_request.pending.as_mut() {
        let expected_teardown = teardown_reason_for(&pending.target);
        let in_live = frame.lifecycle.scope == frame::MatchScope::Live;
        let in_loading = frame.lifecycle.scope == frame::MatchScope::Loading;
        // A leave can arrive after a match-end teardown was requested: a return to the menu
        // finishes on whichever teardown comes, but it must still wait for one.
        match pending.phase {
            SessionSwapPhase::Requested if in_live => {
                session.teardown_request.0 = Some(expected_teardown);
                pending.phase = SessionSwapPhase::WaitingForTeardown;
            }
            SessionSwapPhase::Requested | SessionSwapPhase::WaitingForTeardown
                if matches!(pending.phase, SessionSwapPhase::Requested) || !in_live =>
            {
                if matches!(pending.target, SessionSwapTarget::Menu { .. }) {
                    session
                        .scope_control
                        .return_to_menu(Some(expected_teardown));
                } else if !in_loading {
                    session.scope_control.begin_load();
                }
                finish = occupy_swap(frame, net, pending);
            }
            SessionSwapPhase::WaitingForInstall
                if matches!(pending.target, SessionSwapTarget::Menu { .. }) =>
            {
                session
                    .scope_control
                    .return_to_menu(Some(expected_teardown));
                finish = occupy_swap(frame, net, pending);
            }
            SessionSwapPhase::WaitingForInstall
                if let Some(fact) = frame.installed_match.as_ref().filter(|_| in_live) =>
            {
                finish = Some(SessionSwapResult::Installed {
                    zone: fact.zone.clone(),
                });
            }
            _ => {}
        }
    }
    if let Some(completed) = finish {
        let done_target = match &completed {
            SessionSwapResult::Installed { zone } => format!("installed:{zone}"),
            SessionSwapResult::Menu => "menu".into(),
            SessionSwapResult::Failed { zone, .. } => format!("failed:{zone}"),
        };
        perf::instant!("swap", "iw4l.sim", |ctx| {
            let (phase, target): (&str, &str) = ("done", &done_target);
            ctx.arg("phase", phase);
            ctx.arg("target", target);
        });
        session.session_swap_request.pending = None;
        session.session_swap_request.checkpoint = None;
        session.session_swap_request.completed = Some(completed);
    }
}

pub(crate) fn run_exit_level(frame: &FrameState, session: &mut crate::SessionState) {
    if frame
        .exit_level_called
        .read(&mut session.exit_level_cursor)
        .next()
        .is_none()
    {
        return;
    }
    match session.session_swap_request.request_menu() {
        Ok(()) => diag::info!(Sim, "session: exitLevel( false ) → lobby"),
        Err(err) => diag::info!(Sim, "session: exitLevel refused — {err}"),
    }
}

pub(crate) fn run_campaign_level(frame: &FrameState, session: &mut crate::SessionState) {
    let Some(frame::CampaignLevelCalled(level)) = frame
        .campaign_level_called
        .read(&mut session.campaign_level_cursor)
        .last()
    else {
        return;
    };
    let requested = if level.is_empty() {
        session.session_swap_request.request_menu()
    } else {
        session
            .session_swap_request
            .request_campaign_zone(level.clone())
    };
    match requested {
        Ok(()) => diag::info!(Sim, "session: campaign → '{level}'"),
        Err(err) => diag::info!(Sim, "session: campaign level '{level}' refused — {err}"),
    }
}

#[derive(Default)]
pub struct RetirementRuntime {
    state: frame::retire::RetirementState,
}

impl RetirementRuntime {
    pub fn update(&mut self, frame: &mut FrameState) {
        let reclaim_heap = frame.lifecycle.scope == frame::MatchScope::Absent;
        let retiring = &mut self.state;
        retiring.accept(&mut frame.retiring);

        let (batch, teardown) = retiring.take_batch();
        if batch.is_empty() {
            return;
        }
        let values = batch.len();
        let guard = retiring.ship(teardown);
        assets::spawn_load(async move {
            drop(batch);
            if guard.settle() == Some(0) {
                if reclaim_heap {
                    let trim_ms = diag::release_freed_heap().as_secs_f32() * 1000.0;
                    diag::info!(
                        Sim,
                        "session: released freed teardown heap in {trim_ms:.1} ms"
                    );
                    if let Some(summary) = diag::format_alloc_tag_summary(1.0) {
                        diag::info!(Sim, "heap_by_tag (after_disconnect): {summary}");
                    }
                }
                diag::lifecycle_boundary("retirement_settled", &format!(" values={values}"));
            }
        })
        .detach();
        let (jobs, total, waiting) = retiring.counts();
        diag::info!(
            Sim,
            "session: retired {values} value(s) off the frame (batches={jobs} values={total} waiting={waiting})"
        );
        if teardown {
            diag::lifecycle_boundary(
                "old_runtime_teardown_complete",
                &format!(" values={values} in_flight={}", retiring.in_flight()),
            );
        }
    }
}

fn joined_in_match(state: Option<&net::MasterBridgeState>) -> Option<bool> {
    match state {
        Some(net::MasterBridgeState::Joined { in_match, .. }) => Some(*in_match),
        _ => None,
    }
}

fn peer_should_leave_match(was_in_match: bool, in_match: bool) -> bool {
    was_in_match && !in_match
}

fn journal_has_match_ended(presented: Option<&PresentedSnapshot>) -> bool {
    presented.and_then(|p| p.snapshot()).is_some_and(|snap| {
        snap.meta
            .journal
            .iter()
            .any(|r| matches!(r.event, sim::SimEvent::MatchEnded { .. }))
    })
}

fn udp_peer_exit_applies(role: RuntimeRole, master_joined: bool, has_world: bool) -> bool {
    role == RuntimeRole::Client && !master_joined && has_world
}

fn udp_match_ended_rising(latched: bool, journal_has: bool) -> bool {
    journal_has && !latched
}

fn connection_notice(reason: &str) -> String {
    let reason = reason
        .strip_prefix("handshake rejected: ")
        .or_else(|| reason.strip_prefix("join admission: "))
        .unwrap_or(reason);
    let message = if reason.starts_with("class catalog mismatch") {
        "Your class rules differ from the host's. Both players need the same game build."
    } else if reason.starts_with("map content mismatch") {
        "Your map data differs from the host's. Both players need the same map data to join."
    } else if reason.starts_with("weapon table mismatch") {
        "Your weapon data differs from the host's. Check that both players use the same build and game content."
    } else {
        reason
    };
    if message.chars().count() > 420 {
        format!(
            "{}…\nSee the log for details.",
            message.chars().take(420).collect::<String>()
        )
    } else {
        message.to_owned()
    }
}

pub(crate) fn run_peer_lobby_return(
    frame: &mut FrameState,
    net: &NetState,
    session: &mut crate::SessionState,
) {
    if frame.ui_menu_dvars.get("ui_password_pending") == Some("1") {
        return;
    }
    let held = net.master_bridge.as_ref().map(|b| b.state());
    if net.signon.phase.is_failed()
        || matches!(
            held.as_ref(),
            Some(
                net::MasterBridgeState::Failed { .. }
                    | net::MasterBridgeState::Closed { .. }
                    | net::MasterBridgeState::Left { .. }
            )
        )
    {
        let incarnation = net
            .master_bridge
            .as_ref()
            .map(|bridge| bridge.incarnation())
            .unwrap_or(0);
        if session.peer_lobby_terminal_cleanup != Some(incarnation) {
            match session.session_swap_request.request_menu() {
                Ok(()) => {
                    session.peer_lobby_terminal_cleanup = Some(incarnation);
                    // Keep the notice outside cgame: teardown clears SignonState
                    // and the menu stack before the frontend becomes interactive.
                    let reason = match held.as_ref() {
                        Some(net::MasterBridgeState::Failed { error, .. }) => {
                            Some(error.source.clone())
                        }
                        Some(net::MasterBridgeState::Closed { reason, .. }) => {
                            Some(net::SignonFailReason::SessionClosed(*reason).to_string())
                        }
                        Some(net::MasterBridgeState::Left { .. }) => None,
                        _ => match &net.signon.phase {
                            net::SignonPhase::Failed(net::SignonFailReason::Transport {
                                source,
                                ..
                            }) => Some(source.clone()),
                            net::SignonPhase::Failed(reason) => Some(reason.to_string()),
                            _ => None,
                        },
                    };
                    if let Some(reason) = reason {
                        frame
                            .ui_menu_dvars
                            .set("partyend_reason", connection_notice(&reason));
                        frame.ui_menu_dvars.set("ui_connection_error", "1");
                    }
                    diag::info!(Sim, "session: peer terminal → lobby");
                }
                Err(err) => diag::info!(Sim, "session: peer terminal lobby refused — {err}"),
            }
        }
        session.peer_lobby_live = false;
        return;
    }
    session.peer_lobby_terminal_cleanup = None;
    let Some(in_match) = joined_in_match(held.as_ref()) else {
        session.peer_lobby_live = false;
        return;
    };
    if peer_should_leave_match(session.peer_lobby_live, in_match) {
        match session.session_swap_request.request_menu() {
            Ok(()) => diag::info!(Sim, "session: peer match ended → lobby"),
            Err(err) => diag::info!(Sim, "session: peer lobby return refused — {err}"),
        }
    }
    session.peer_lobby_live = in_match;
}

pub(crate) fn run_udp_peer_lobby_return(
    frame: &FrameState,
    net: &NetState,
    session: &mut crate::SessionState,
) {
    let master_joined = joined_in_match(net.master_bridge.as_ref().map(|b| b.state()).as_ref())
        .is_some();
    let has_world = frame.lifecycle.scope == frame::MatchScope::Live;
    if !udp_peer_exit_applies(frame.role, master_joined, has_world) {
        session.udp_peer_latched = false;
        return;
    }
    let journal_has = journal_has_match_ended(Some(&net.presented));
    if udp_match_ended_rising(session.udp_peer_latched, journal_has) {
        match session.session_swap_request.request_menu() {
            Ok(()) => diag::info!(Sim, "session: udp MatchEnded → lobby"),
            Err(err) => diag::info!(Sim, "session: udp lobby return refused — {err}"),
        }
    }
    if journal_has {
        session.udp_peer_latched = true;
    }
}

pub(crate) fn follow_master_match(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &mut crate::SessionState,
) {
    if let Some(offer) = net.master_match_start.take() {
        session.master_match_pending = Some((offer, false));
    }
    let Some((offer, retiring)) = session.master_match_pending.as_mut() else {
        return;
    };
    let Some(bridge) = net.master_bridge.as_ref() else {
        session.master_match_pending = None;
        return;
    };
    let state = bridge.state();
    if !state.in_match() || state.identity().match_key() != offer.match_key {
        session.master_match_pending = None;
        return;
    }
    let host = matches!(state, net::MasterBridgeState::Hosting { .. });
    let identity_zone = frame
        .launch_identity
        .as_ref()
        .map_or("", |id| id.zone.as_str());
    if frame.lifecycle.scope == frame::MatchScope::Live
        && session.live_world_identity.as_ref().is_some_and(|live| {
            live.match_key == offer.match_key
                || (host
                    && live.match_key.is_none()
                    && session
                        .merged_map
                        .as_ref()
                        .map_or(identity_zone, |merged| merged.recording_name())
                        == offer.map)
        })
    {
        session.master_match_pending = None;
        return;
    }
    let loading = session.load_runtime.busy()
        || session.load_runtime.request.is_some()
        || session.prepared_match_ready.is_some();
    if !*retiring
        && (frame.lifecycle.scope == frame::MatchScope::Live
            || loading
            || session.session_swap_request.pending.is_some())
    {
        if let Err(error) = session.session_swap_request.request_menu() {
            diag::warn!(Net, "master match teardown refused: {error}");
            return;
        }
        *retiring = true;
        return;
    }
    if frame.lifecycle.scope == frame::MatchScope::Live
        || loading
        || session.session_swap_request.pending.is_some()
    {
        return;
    }
    let Some(mode) = sim::HostGameModeSelection::from_token(&offer.mode) else {
        diag::warn!(Net, "master match mode refused: {}", offer.mode);
        session.master_match_pending = None;
        return;
    };
    frame.role = if host {
        RuntimeRole::Listen
    } else {
        RuntimeRole::Client
    };
    session.host_game_mode_selection = Some(mode);
    frame.asset_families = Some(offer.families.clone());
    match session.session_swap_request.request_zone(offer.map.clone()) {
        Ok(()) => {
            diag::info!(
                Net,
                "master match {}:{} -> session load {}",
                bridge.incarnation(),
                offer.match_key.match_epoch,
                offer.map
            );
            session.master_match_pending = None;
        }
        Err(error) => diag::warn!(Net, "master match load refused: {error}"),
    }
}

pub(crate) fn request_teardown(session: &mut crate::SessionState) {
    if let Some(reason) = session.teardown_request.0.take() {
        session.scope_control.tear_down(reason);
    }
}

pub(crate) fn run_session_transitions(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &mut crate::SessionState,
) {
    run_exit_level(frame, session);
    run_campaign_level(frame, session);
    run_peer_lobby_return(frame, net, session);
    run_udp_peer_lobby_return(frame, net, session);
    request_teardown(session);
    run_session_swap(frame, net, session);
}
