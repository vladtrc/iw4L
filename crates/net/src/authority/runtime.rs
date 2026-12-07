use std::collections::HashMap;

use crate::NetState;
use crate::client::predict::CmdSeq;
use frame::{CampaignLevelCalled, ExitLevelCalled, FrameState};
use sim::ClientId;

#[derive(Default)]
pub struct AuthorityWorld(pub sim::SimWorld);

#[derive(Debug, Default)]
pub struct ClientShotSamples(pub HashMap<(ClientId, i32), sim::ShotSampleProvenance>);

impl ClientShotSamples {
    pub fn note(&mut self, id: ClientId, command_time: i32, sample: sim::ShotSampleProvenance) {
        self.0.insert((id, command_time), sample);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AuthorityInputGate {
    pub local_cmds_enabled: bool,
}

#[derive(Default)]
pub struct PendingAuthorityInput(pub Option<sim::TickInput>);

#[derive(Default)]
pub struct PendingAcks(pub Vec<(ClientId, CmdSeq)>);

#[derive(Default)]
pub struct PendingStepResult(pub Option<ServerTickData>);

#[derive(Default)]
pub struct ServerTick(pub Option<ServerTickData>);

pub type ServerTickData = sim::TickResult;

#[derive(Default)]
pub struct NetDiagnostics {
    pub line: Option<String>,
}

pub(crate) fn stamp_authority_edge<const EDGE: u8>() {
    if EDGE > 0 {
        authority_toc_span(EDGE as usize - 1).end();
    }
    if (EDGE as usize) < 7 {
        authority_toc_span(EDGE as usize).begin();
    }
}

fn authority_toc_span(slot: usize) -> perf::Span {
    match slot {
        0 => perf::span!("Advance", "iw4l.sim", handle),
        1 => perf::span!("Ingress", "iw4l.sim", handle),
        2 => perf::span!("Gather", "iw4l.sim", handle),
        3 => perf::span!("Step", "iw4l.sim", handle),
        4 => perf::span!("Snapshot", "iw4l.sim", handle),
        5 => perf::span!("Fanout", "iw4l.sim", handle),
        6 => perf::span!("Bookkeeping", "iw4l.sim", handle),
        _ => unreachable!("authority phase slot {slot}"),
    }
}

pub(crate) fn begin_fixed_span(net: &mut NetState) {
    if !net.fixed_span_open {
        perf::span!("FixedUpdate", "iw4l.sim", begin);
        net.fixed_span_open = true;
    }
}

pub fn end_fixed_span(net: &mut NetState) {
    if net.fixed_span_open {
        perf::span!("FixedUpdate", "iw4l.sim", end);
        net.fixed_span_open = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthorityLoadHold(pub bool);

impl Default for AuthorityLoadHold {
    fn default() -> Self {
        Self(true)
    }
}

impl AuthorityLoadHold {
    pub fn get(self) -> bool {
        self.0
    }
}

pub fn authority_should_tick(frame: &FrameState, net: &NetState) -> bool {
    frame.role.runs_authority()
        && frame::visual_golden::tick_limit().is_none_or(|limit| net.authority_clock.tick < limit)
        && net
            .authority_world
            .as_ref()
            .is_some_and(|world| world.0.clip_brush_count() > 0)
        && !net.authority_load_hold.0
}

#[derive(Debug, Default)]
pub struct PendingConnectionFaults(pub Vec<(ClientId, String)>);

pub(crate) fn apply_connection_faults(net: &mut NetState) {
    if net.pending_connection_faults.0.is_empty() {
        return;
    }
    let Some(world) = net.authority_world.as_mut() else {
        return;
    };
    for (client, reason) in net.pending_connection_faults.0.drain(..) {
        if let Some(hub) = net.udp_authority_hub.as_mut() {
            hub.retire_client_with_reason(client, &reason);
        }
        world.0.retire_client(client);
    }
}

#[derive(Debug, Default)]
pub struct LastAuthorityRoster(Vec<ClientId>);

pub(crate) fn retire_departed_peers(net: &mut NetState) {
    let Some(tick) = net.server_tick.0.as_ref() else {
        return;
    };
    let roster: Vec<ClientId> = tick
        .snapshot
        .meta
        .clients
        .iter()
        .map(|(id, _)| *id)
        .collect();
    for client in net.last_authority_roster.0.iter().copied() {
        if roster.contains(&client) {
            continue;
        }
        if let Some(hub) = net.udp_authority_hub.as_mut() {
            hub.retire_client(client);
        }
        if let Some(input) = net.pending_authority_input.0.as_mut() {
            input.cmds.retain(|command| command.client != client);
            input.actions.retain(|(id, _)| *id != client);
        }
        net.pending_acks.0.retain(|(id, _)| *id != client);
        net.cmd_inbox.retire_client(client);
        net.action_inbox.retire_client(client);
        net.reliable_hub.retire(client);
        net.client_shot_samples.0.retain(|(id, _), _| *id != client);
        diag::info!(Net, "retire: client {} dropped from the roster", client.0);
    }
    net.last_authority_roster.0 = roster;
}

pub(crate) fn advance_authority_clock(net: &mut NetState) {
    net.server_tick.0 = None;
    net.pending_step_result.0 = None;
    net.authority_clock.advance();
}

pub(crate) fn ingress_authority(frame: &FrameState, net: &mut NetState) {
    if frame.role.runs_client() {
        net.reliable_hub
            .ack(net.local_present_client.0, net.client_reliable_ack.0);
    }
    let match_key = net
        .master_bridge
        .as_ref()
        .map(|bridge| bridge.state().identity().match_key())
        .unwrap_or(frame::MatchKey::NONE);
    if let (Some(hub), Some(world)) = (net.udp_authority_hub.as_mut(), net.authority_world.as_mut())
        && let Err(e) = hub.ingress(
            &mut net.cmd_inbox,
            &mut net.action_inbox,
            Some(&mut net.reliable_hub),
            Some((&mut world.0, match_key)),
        )
    {
        diag::warn!(Net, "udp ingress: {e}");
    }
}

pub(crate) fn gather_authority_input(frame: &FrameState, net: &mut NetState) {
    net.pending_connection_faults
        .0
        .extend(net.reliable_hub.overflowed_clients().map(|client| {
            (
                client,
                "ReliableControlOverflow: outcome unknown".to_owned(),
            )
        }));
    net.pending_connection_faults.0.extend(
        net.action_inbox
            .take_overflowed()
            .map(|client| (client, "ActionQueueOverflow: outcome unknown".to_owned())),
    );
    let mut actions = net.action_inbox.gather();
    let gathered = net.cmd_inbox.take_for_tick(net.authority_clock.time_ms);

    net.client_shot_samples.0.clear();
    for (client, command_time, sample) in gathered.samples {
        net.client_shot_samples.note(client, command_time, sample);
    }

    for (client, fault) in gathered.backlog_faults {
        diag::warn!(Net, "client {}: {fault}", client.0);
        net.pending_connection_faults
            .0
            .push((client, fault.to_string()));
    }
    let (mut cmds, mut acks) = (gathered.cmds, gathered.acks);
    if !net.authority_input_gate.local_cmds_enabled && frame.role.runs_client() {
        let local = net.local_present_client.0;
        cmds.retain(|command| command.client != local);
        acks.retain(|(id, _)| *id != local);
        net.client_shot_samples.0.retain(|(id, _), _| *id != local);
    }
    for (client, _) in &net.pending_connection_faults.0 {
        cmds.retain(|command| command.client != *client);
        acks.retain(|(id, _)| id != client);
        actions.retain(|(id, _)| id != client);
        net.client_shot_samples.0.retain(|(id, _), _| id != client);
        net.cmd_inbox.retire_client(*client);
        net.action_inbox.retire_client(*client);
    }
    net.pending_acks.0 = acks;
    net.pending_authority_input.0 = Some(sim::TickInput {
        cmds,
        actions,
        shot_samples: net
            .client_shot_samples
            .0
            .iter()
            .map(|(key, sample)| (*key, *sample))
            .collect(),
    });
}

pub(crate) fn step_authority(frame: &mut FrameState, net: &mut NetState) {
    let Some(world) = net.authority_world.as_mut() else {
        return;
    };
    let Some(input) = net.pending_authority_input.0.take() else {
        return;
    };

    let stepped = sim::try_step(
        &mut world.0,
        sim::Tick(net.authority_clock.tick),
        &input,
        crate::AUTHORITY_MS,
    );
    let Ok(result) = stepped else {
        if let Some(fault) = world.0.take_script_fault() {
            perf::instant!("gsc_terminal_fault", "iw4l.sim",
                "module" => fault.location.module.as_str(), "function" => fault.location.function.as_str(),
                "fault" => fault.message.as_str());
            diag::error!(Sim, "GSC execution failed: {fault}");
            diag::script_boundary(
                "fault",
                &format!(" fault=\"{}\"", fault.message.replace('"', "'")),
            );
            frame.exit_level_called.push(ExitLevelCalled);
        }
        return;
    };
    net.pending_step_result.0 = Some(result);
}

pub(crate) fn publish_server_tick(net: &mut NetState) {
    if let Some(tick) = net.pending_step_result.0.as_ref() {
        queue_reliable_events(&mut net.reliable_hub, tick);
    }

    net.server_tick.0 = net.pending_step_result.0.take();
}

fn queue_reliable_events(reliable: &mut crate::ReliableEventHub, tick: &ServerTickData) {
    let recipients: Vec<ClientId> = tick
        .snapshot
        .meta
        .clients
        .iter()
        .map(|(id, _)| *id)
        .collect();
    for record in &tick.snapshot.meta.journal {
        if !sim::sim_event_is_reliable(&record.event) {
            continue;
        }
        for client in &recipients {
            if record.audience.projects_to(*client) {
                reliable.push_event(*client, record.event);
            }
        }
    }
}

pub(crate) fn fanout_loopback(frame: &mut FrameState, net: &mut NetState) {
    let Some(tick) = net.server_tick.0.as_ref() else {
        return;
    };
    let Some(world) = net.authority_world.as_mut() else {
        return;
    };
    for (client, reason) in tick.effects.kicks.iter().cloned() {
        net.reliable_hub
            .queue_mut(client)
            .push(crate::ReliableRow::Failure(reason.clone()));
        net.pending_connection_faults.0.push((client, reason));
    }
    net.pending_player_card
        .adopt_events(&tick.effects.player_cards);
    net.pending_game_notify.adopt_prints(&tick.effects.prints);
    net.pending_svc_sounds
        .adopt_sounds(&tick.effects.local_sounds);
    for (client, _) in &tick.snapshot.meta.clients {
        for update in &tick.effects.objective_updates {
            net.reliable_hub
                .queue_mut(*client)
                .push(crate::ReliableRow::Objective(update.clone()));
        }
    }
    crate::svc_script_audio::fanout_script_audio(
        &mut net.reliable_hub,
        tick.snapshot.meta.clients.iter().map(|(id, _)| *id),
        &tick.effects.script_audio,
    );
    let now_ms = net.authority_clock.time_ms;
    crate::policy::killcam::play_script_seats(
        &mut net.active_killcams,
        &net.frame_archive,
        now_ms,
        &tick.script_seats,
    );
    for (viewer, seat) in &tick.script_seats {
        if seat.archive_ms > 0
            && let Some(session) = net.active_killcams.get(*viewer)
            && session.archivetime_ms != seat.archive_ms
        {
            world
                .0
                .set_script_archive_time(*viewer, seat.archive_ms, session.archivetime_ms);
        }
    }
    if tick.script_exit_level {
        frame.exit_level_called.push(ExitLevelCalled);
        diag::info!(Sim, "exitLevel: called by the match scripts");
    }
    if let Some(level) = &tick.campaign_level {
        frame
            .campaign_level_called
            .write(CampaignLevelCalled(level.clone()));
    }

    let runs_client = frame.role.runs_client();
    let local_id = (runs_client && !frame.headless).then_some(net.local_present_client.0);
    let mut listen_snapshot = tick.snapshot.clone();
    let mut seat_applied = 0i32;
    let mut seat_lookup_tick = None;
    if let Some(local) = local_id {
        let (out, sample) = crate::policy::seat::snapshot_and_sample_for_viewer(
            &net.frame_archive,
            &net.active_killcams,
            &tick.snapshot,
            local,
            now_ms,
        );
        listen_snapshot = out;
        if let Some(sample) = sample {
            seat_applied = 1;
            seat_lookup_tick = sample.lookup.tick.map(|t| t.0 as i32);
        }
    } else if frame.headless {
        // Headless arena server: never project ClientId(0)'s spectator seat onto
        // live ticks (which would spawn a ghost soldier inside the watched bot's FPV).
        // During final killcam, project the killcam onto the first bot viewer (min ClientId != 0)
        // without overwriting other bots' archived PlayerStates (so the victim's real body
        // stays visible in the killcam and no ghost seat spawns inside the camera).
        let first_bot_viewer = net
            .active_killcams
            .viewers()
            .into_iter()
            .filter(|viewer| {
                *viewer != net.local_present_client.0
                    && net
                        .active_killcams
                        .get(*viewer)
                        .is_some_and(|session| session.final_kill)
            })
            .min_by_key(|c| c.0);
        if let Some(viewer) = first_bot_viewer {
            let (mut out, sample) = crate::policy::seat::snapshot_and_sample_for_viewer(
                &net.frame_archive,
                &net.active_killcams,
                &tick.snapshot,
                viewer,
                now_ms,
            );
            for record in &mut out.meta.entity_events {
                record.audience = sim::EventAudience::All;
            }
            listen_snapshot = out;
            if let Some(sample) = sample {
                seat_applied = 1;
                seat_lookup_tick = sample.lookup.tick.map(|t| t.0 as i32);
            }
        }
    }
    let local_life = local_id.and_then(|local| {
        tick.snapshot
            .meta
            .for_client(local)
            .map(|m| lifecycle_label(m.lifecycle))
    });
    perf::instant!("feel", "iw4l.sim", |ctx| {
        let (
            time_ms,
            lifecycle,
            fanout_seat_applied,
            seat_lookup_tick,
            present_snapshot_delta_time,
        ): (i32, Option<&str>, Option<i32>, Option<i32>, Option<i32>) = (
            now_ms,
            local_life,
            Some(seat_applied),
            seat_lookup_tick,
            local_id.and_then(|id| {
                listen_snapshot
                    .players
                    .iter()
                    .find(|(client, _)| *client == id)
                    .map(|(_, ps)| ps.delta_time)
            }),
        );
        ctx.arg("time_ms", i64::from(time_ms));
        ctx.arg("lifecycle", lifecycle);
        ctx.arg("fanout_seat_applied", fanout_seat_applied.map(i64::from));
        ctx.arg("seat_lookup_tick", seat_lookup_tick.map(i64::from));

        ctx.arg(
            "present_snapshot_delta_time",
            present_snapshot_delta_time.map(i64::from),
        );
    });
    let acks = core::mem::take(&mut net.pending_acks.0);
    let scores_down = runs_client && net.action_input.client.kb.scores.active;
    let mut svc_scores = net
        .pending_scoreboard
        .take_if_due(scores_down, now_ms)
        .then(|| crate::format_scoreboard_from_snapshot(&listen_snapshot));
    let scores_broadcast_due = net.pending_scoreboard.broadcast_due(now_ms);
    for (client, _) in &tick.snapshot.meta.clients {
        let queue = net.reliable_hub.queue_mut(*client);
        for value in net.pending_svc_sounds.take_for(*client) {
            queue.push(crate::ReliableRow::Sound(value));
        }
        let (cards, menus, splashes) = net.pending_player_card.take_for(*client);
        for value in cards {
            queue.push(crate::ReliableRow::Card(value));
        }
        for value in menus {
            queue.push(crate::ReliableRow::Menu(value));
        }
        for value in splashes {
            queue.push(crate::ReliableRow::Splash(value));
        }
        for value in net.pending_game_notify.take_for(*client) {
            queue.push(crate::ReliableRow::Notify(value));
        }
        if scores_broadcast_due {
            queue.push(crate::ReliableRow::Scores(
                crate::format_scoreboard_from_snapshot(&tick.snapshot),
            ));
        }
    }
    net.pending_game_notify.clear_after_fanout();
    if let Some(loopback) = net.listen_loopback.as_mut() {
        let svc = local_id
            .map(|id| net.pending_svc_sounds.take_for(id))
            .unwrap_or_default();
        let (svc_card_slots, svc_open_menus, svc_hud_splashes) = local_id
            .map(|id| net.pending_player_card.take_for(id))
            .unwrap_or_else(|| (Vec::new(), Vec::new(), Vec::new()));
        let svc_game_notifies = local_id
            .map(|id| net.pending_game_notify.take_for(id))
            .unwrap_or_default();
        if let Err(e) = loopback.send_tick(
            &listen_snapshot,
            acks.clone(),
            crate::transport::frame::FrameTail {
                svc_sounds: svc,
                svc_scores: svc_scores.take(),
                svc_card_slots,
                svc_open_menus,
                svc_hud_splashes,
                svc_game_notifies,
                reliable: local_id.map_or_else(crate::ReliablePayload::owes_nothing, |id| {
                    net.reliable_hub.payload(id)
                }),
            },
        ) {
            let line = format!("loopback: send_tick failed: {e}");
            diag::info!(Net, "{line}");
            net.net_diagnostics.get_mut().line = Some(line);
        }
    }
    if let Some(hub) = net.udp_authority_hub.as_mut() {
        let archive = &net.frame_archive;
        let seats = &net.active_killcams;
        if let Err(e) = hub.fanout_with_seats(
            &tick.snapshot,
            &acks,
            |peer, live| {
                crate::policy::seat::snapshot_override_for_viewer(
                    archive, seats, live, peer, now_ms,
                )
            },
            crate::transport::udp_session::FrameServiceQueues {
                sounds: Some(&mut net.pending_svc_sounds),
                playercard: Some(&mut net.pending_player_card),
                notifications: Some(&mut net.pending_game_notify),
            },
            Some(&net.reliable_hub),
            false,
        ) {
            let line = format!("udp fanout: {e}");
            diag::info!(Net, "{line}");
            net.net_diagnostics.get_mut().line = Some(line);
        }
    }
    let stranded = net.pending_svc_sounds.drain_stranded();
    if !stranded.is_empty() {
        diag::info!(
            Net,
            "svc p/h: {} command(s) had no recipient Frame this Fanout (stranded {})",
            stranded.len(),
            net.pending_svc_sounds.stranded
        );
    }
    let pc_stranded = net.pending_player_card.drain_stranded();
    if pc_stranded > 0 {
        diag::info!(
            Net,
            "svc K/u: {pc_stranded} command(s) had no recipient Frame this Fanout (stranded {})",
            net.pending_player_card.stranded
        );
    }
    net.pending_game_notify.clear_after_fanout();
}

pub fn authority_bookkeeping(net: &mut NetState) {
    let budget = net.archive_budget.unwrap_or_default().0;
    if net.frame_archive.budget() != budget {
        net.frame_archive.set_budget(budget);
    }
    if let Some(tick) = net.server_tick.0.as_ref() {
        net.frame_archive
            .push_snapshot(&tick.snapshot, &net.active_killcams.viewers());
    }
}

fn lifecycle_label(life: sim::ClientLifecycle) -> &'static str {
    match life {
        sim::ClientLifecycle::Connecting => "Connecting",
        sim::ClientLifecycle::ChoosingClass => "ChoosingClass",
        sim::ClientLifecycle::SpawnPending => "SpawnPending",
        sim::ClientLifecycle::Alive => "Alive",
        sim::ClientLifecycle::Dead => "Dead",
        sim::ClientLifecycle::RespawnPending => "RespawnPending",
        sim::ClientLifecycle::Spectating => "Spectating",
        sim::ClientLifecycle::Intermission => "Intermission",
    }
}
