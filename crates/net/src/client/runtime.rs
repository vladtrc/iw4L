use input_iw4::{AdjustAnglesInput, CL_ANGLESPEEDKEY_DEFAULT, CL_PITCHSPEED_DEFAULT};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use entity_iw4::EntityEventKind;
use frame::clock::prelude::*;
use frame::{FrameState, RuntimeRole};
use playerstate_iw4::UserCmd;

use crate::NetState;
use crate::ServerTime;
use crate::authority::inbox::{AUTHORITY_MS, MAX_REDUNDANT_CMDS};
use crate::client::input::{
    ClientActionInput, build_usercmd, frame_time_msec, key_frame_msec, remote_control_axes,
};
use crate::client::predict::{ClientPrediction, CmdSeq};
use crate::client::presentation::presented::{
    PresentLocalCensus, PresentedSnapshot, interpolate_player_state, keep_interpolated_player_clear,
};
use crate::client::proxy::{ProxySample, RemoteProxy};
use crate::client::realtime::ClientRealtime;
use crate::transport::loopback_live::ReceivedTick;
use sim::Snapshot;

pub struct ClientPredictionState(pub ClientPrediction);

use crate::{ClientCollision, ClientLevel};

#[derive(Default)]
pub struct PendingPresentedEntityEvents {
    pub live: Vec<sim::EntityEventRecord>,

    pub archived: Vec<sim::EntityEventRecord>,

    pub in_killcam: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImpactOccurrence {
    pub tick: sim::Tick,
    pub cause: Option<sim::FireCause>,
    pub attacker: i32,
    pub correlation: u32,
    pub pellet: u16,
    pub segment: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct AcceptedImpact {
    pub occurrence: ImpactOccurrence,
    pub record: sim::PelletFxRecord,
}

#[derive(Clone, Copy, Debug)]
pub struct ImpactReconstruction;

#[derive(Default)]
pub struct PendingAcceptedImpacts(Vec<(sim::Tick, sim::PelletFxRecord)>);

#[derive(Default)]
pub(crate) struct ImpactCursor {
    replay_tick: Option<sim::Tick>,
    seen: std::collections::HashSet<ImpactOccurrence>,
    order: VecDeque<ImpactOccurrence>,
}

pub(crate) fn publish_accepted_impacts(net: &mut NetState) {
    let mut accepted = std::mem::take(&mut net.pending_accepted_impacts.0);
    if net.presented.is_archived_replay()
        && let Some(snapshot) = net.presented.snapshot()
    {
        let (gap, records) = net
            .remote_proxy
            .0
            .impact_window(net.impact_cursor.replay_tick, snapshot.tick);
        if gap.is_some() {
            net.impact_cursor.seen.clear();
            net.impact_cursor.order.clear();
            net.impact_reconstruction.push(ImpactReconstruction);
        }
        if records.is_empty() && net.impact_cursor.replay_tick != Some(snapshot.tick) {
            accepted.extend(
                snapshot
                    .meta
                    .pellet_fx
                    .iter()
                    .copied()
                    .map(|record| (snapshot.tick, record)),
            );
        } else {
            accepted.extend(records);
        }
        net.impact_cursor.replay_tick = Some(snapshot.tick);
    }
    for (tick, record) in accepted {
        if record.normal == [0.0; 3] {
            continue;
        }
        let occurrence = ImpactOccurrence {
            tick: if record.fire_cause.is_some() {
                sim::Tick(0)
            } else {
                tick
            },
            cause: record.fire_cause,
            attacker: record.attacker,
            correlation: record.correlation,
            pellet: record.pellet,
            segment: record.segment,
        };
        if !net.impact_cursor.seen.insert(occurrence) {
            continue;
        }
        net.impact_cursor.order.push_back(occurrence);
        while net.impact_cursor.order.len() > 4096 {
            if let Some(old) = net.impact_cursor.order.pop_front() {
                net.impact_cursor.seen.remove(&old);
            }
        }
        if net.presented.is_archived_replay() {
            net.pending_pellet_fx.0.push(record);
        }
        net.accepted_impacts
            .push(AcceptedImpact { occurrence, record });
    }
    let excess = net.pending_pellet_fx.0.len().saturating_sub(8192);
    net.pending_pellet_fx.0.drain(..excess);
}

#[derive(Default)]
pub struct PendingPelletFx(pub(crate) Vec<sim::PelletFxRecord>);

impl PendingPelletFx {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn take(&mut self) -> Vec<sim::PelletFxRecord> {
        core::mem::take(&mut self.0)
    }
}

fn collect_received_entity_events(
    last_tick: Option<sim::Tick>,
    local: sim::ClientId,
    snapshot: &mut Snapshot,
    pending: &mut PendingPresentedEntityEvents,
) -> bool {
    if last_tick.is_some_and(|last| snapshot.tick.0 <= last.0) {
        return false;
    }
    pending.in_killcam = snapshot
        .meta
        .for_client(local)
        .is_some_and(|m| m.killcam_hud.is_some());
    if pending.in_killcam {
        pending.archived.append(&mut snapshot.meta.entity_events);
    } else {
        pending.live.append(&mut snapshot.meta.entity_events);
    }
    true
}

impl Default for ClientPredictionState {
    fn default() -> Self {
        Self(ClientPrediction::new(sim::ClientId(0)))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ClockTick {
    pub released: u32,

    pub dropped: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ClientClock {
    pub accumulator_ms: f32,

    pub dropped_slots: u32,
}

impl ClientClock {
    pub fn tick(&mut self, delta_ms: f32) -> ClockTick {
        let before = self.accumulator_ms;
        self.accumulator_ms += delta_ms;
        if self.accumulator_ms < AUTHORITY_MS as f32 {
            return ClockTick {
                released: 0,
                dropped: 0,
            };
        }
        let slots = (self.accumulator_ms / AUTHORITY_MS as f32).floor() as u32;
        let dropped = slots.saturating_sub(1);
        self.dropped_slots = self.dropped_slots.wrapping_add(dropped);
        self.accumulator_ms %= AUTHORITY_MS as f32;

        if self.accumulator_ms >= AUTHORITY_MS as f32 - 0.0005 {
            self.accumulator_ms = 0.0;
        }
        debug_assert!(
            self.accumulator_ms >= 0.0 && self.accumulator_ms < AUTHORITY_MS as f32,
            "clock debt after tick: before={before} dt={delta_ms} after={}",
            self.accumulator_ms
        );
        ClockTick {
            released: 1,
            dropped,
        }
    }

    pub fn debt_ms(&self) -> f32 {
        self.accumulator_ms
    }
}

#[derive(Default)]
pub struct ReceivedTicks(pub VecDeque<ReceivedTick>);

#[derive(Default, Debug)]
pub struct LastAdoptedSnapshot {
    pub snap: Option<Arc<Snapshot>>,
    pub next_snap: Option<Arc<Snapshot>>,

    pub applied_this_frame: bool,
    pub(crate) prediction_ack: Option<CmdSeq>,

    pub adopted_at: Option<std::time::Instant>,
}

impl LastAdoptedSnapshot {
    pub fn since_adopted(&self) -> Option<std::time::Duration> {
        self.adopted_at.map(|at| at.elapsed())
    }

    pub fn next(&self) -> Option<&Snapshot> {
        self.next_snap.as_deref()
    }

    pub fn sound_alias_name(&self, index: u8) -> Option<&str> {
        for snap in [self.next_snap.as_ref(), self.snap.as_ref()]
            .into_iter()
            .flatten()
        {
            if let Some((_, name)) = snap.meta.sound_aliases.iter().find(|(i, _)| *i == index) {
                return Some(name.as_str());
            }
        }
        None
    }

    pub fn effect_name(&self, index: u8) -> Option<&str> {
        self.next().and_then(|snap| {
            snap.meta
                .effect_names
                .iter()
                .find(|(i, _)| *i == index)
                .map(|(_, name)| name.as_str())
        })
    }
}

#[derive(Default, Debug, Clone)]
pub struct PendingClientSends {
    cmds: VecDeque<(CmdSeq, UserCmd, sim::ShotSampleProvenance)>,

    evicted_unacked: u32,

    acknowledged: Option<CmdSeq>,
}

impl PendingClientSends {
    pub fn len(&self) -> usize {
        self.cmds.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    pub fn push(&mut self, seq: CmdSeq, cmd: UserCmd, sample: sim::ShotSampleProvenance) {
        if self.cmds.len() >= MAX_REDUNDANT_CMDS {
            self.evicted_unacked = self.evicted_unacked.saturating_add(1);
            return;
        }
        self.cmds.push_back((seq, cmd, sample));
    }

    pub fn evicted_unacked(&self) -> u32 {
        self.evicted_unacked
    }

    pub fn clear_acknowledged(&mut self, acked: CmdSeq) {
        self.acknowledged = Some(self.acknowledged.map_or(acked, |last| last.max(acked)));
        while self
            .cmds
            .front()
            .is_some_and(|(seq, _, _)| seq.0 <= acked.0)
        {
            self.cmds.pop_front();
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = &(CmdSeq, UserCmd, sim::ShotSampleProvenance)> {
        self.cmds.iter()
    }

    pub fn has_command_capacity(&self, server_time: i32) -> bool {
        if self.len() >= MAX_REDUNDANT_CMDS {
            return false;
        }
        // Reserve one full step for the gap from the authority's last consumed
        // command. Bound unacknowledged work before allocating a sequence: after
        // a delayed ACK we can resume without dropping commands or leaving holes.
        let step = crate::authority::inbox::COMMAND_TIME_STEP_MS;
        let mut work = step;
        let mut previous: Option<i32> = None;
        for time in self
            .cmds
            .iter()
            .map(|(_, cmd, _)| cmd.server_time)
            .chain(std::iter::once(server_time))
        {
            if let Some(previous) = previous {
                work = work.saturating_add(time.saturating_sub(previous).clamp(0, step));
            }
            previous = Some(time);
        }
        work <= crate::authority::inbox::MAX_QUEUED_COMMAND_MS
    }

    pub fn oldest_seq(&self) -> Option<CmdSeq> {
        self.cmds.front().map(|(seq, _, _)| *seq)
    }

    pub fn newest_seq(&self) -> Option<CmdSeq> {
        self.cmds.back().map(|(seq, _, _)| *seq)
    }
}

#[derive(Default)]
pub struct ClientCmdTemplate {
    pub cmd: UserCmd,
    pub ready: bool,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct WeaponSelect {
    pub index: u32,

    pub time: i32,

    pub life_sequence: u32,

    pub held_index: u32,

    pub last_primary: u32,
    pub mapped_index: u32,
    pub pickup_seq: u32,
}

pub fn follow_held_weapon_select(
    select: &mut WeaponSelect,
    ps_weapon: u32,
    life_sequence: u32,
    cg_time: i32,
) {
    if ps_weapon == 0 {
        return;
    }
    if select.index == 0
        || select.life_sequence != life_sequence
        || (select.index == select.held_index && ps_weapon != select.held_index)
    {
        select.index = ps_weapon;
        select.mapped_index = ps_weapon;
        select.last_primary = 0;
        select.life_sequence = life_sequence;
        select.time = cg_time;
    }
    select.held_index = ps_weapon;
}

pub fn cycle_weapon_select(
    select: &mut WeaponSelect,
    input: &mut input_iw4::ClientInput,
    ps: &playerstate_iw4::PlayerState,
    world: &sim::SimContent,
    time: i32,
    next: bool,
) {
    use input_iw4::weapon_select::{cycle_weapon, weapon_cycle_allowed};
    if !weapon_cycle_allowed(ps, time, select.time, 0, 0) {
        return;
    }

    if (0x10..0x13).contains(&ps.weaponstate_primary) {
        let offhand = ps.off_hand_index.max(0) as u32;
        let cancelable = world
            .weapon_combat_row(offhand)
            .unwrap_or_else(weapon_iw4::WeaponCombatFacts::none)
            .offhand_hold_is_cancelable
            .unwrap_or(false);
        if cancelable {
            input.offhand_hold_cancel = true;
            return;
        }
    }
    select.time = time;
    if world.weapon_combat_len() < 2 {
        return;
    }
    let facts = |weapon| {
        world
            .weapon_combat_row(weapon)
            .expect("owned weapon must have a captured catalog row")
    };
    let Some(target) = cycle_weapon(
        &ps.weapons,
        select.index,
        select.mapped_index,
        select.last_primary,
        next,
        |weapon| facts(weapon).inventory_type,
    ) else {
        return;
    };
    let target_facts = facts(target);
    let requires_ammo = target_facts.select_requires_ammo.unwrap_or(false);
    if requires_ammo {
        let ammo_key = weapon_iw4::ammo_table_key(target_facts.ammo_index, target);
        let clip_key = weapon_iw4::clip_table_key(target_facts.clip_index, target);
        if weapon_iw4::get_ammo_player_both_clips(ps, target, ammo_key, clip_key) == 0 {
            return;
        }
    }
    if select.index != target {
        if select.index != 0 && facts(select.index).inventory_type == 0 {
            select.last_primary = select.index;
        }
        select.index = target;
        select.mapped_index = target;
        input_iw4::set_ads(input, false);
    }
}

pub fn listen_prediction_needs_content(
    pred: &ClientPrediction,
    level: &ClientLevel,
    collision: &ClientCollision,
    authority: &sim::SimWorld,
) -> bool {
    if !authority.has_world_clip() {
        return false;
    }
    if !pred.is_armed() || !collision.0.has_world_clip() {
        return true;
    }
    if level.content_digest != authority.content_digest() {
        return true;
    }
    authority.pen_table_loaded() && !level.content.pen_table_loaded()
}

pub fn arm_listen_prediction(frame: &FrameState, net: &mut NetState) {
    if !matches!(frame.role, RuntimeRole::Listen | RuntimeRole::Client) {
        return;
    }
    let Some(authority) = net.authority_world.as_ref() else {
        return;
    };
    if authority
        .0
        .input_program_owns(net.client_prediction.0.local())
    {
        if net.client_prediction.0.is_armed() {
            net.client_prediction.get_mut().0.disarm();
        }
        return;
    }
    if !listen_prediction_needs_content(
        &net.client_prediction.0,
        &net.client_level,
        &net.client_collision,
        &authority.0,
    ) {
        return;
    }
    net.client_prediction.get_mut().0.arm();
    net.client_level = ClientLevel::from_world(&authority.0);
    net.client_collision.0 = authority.0.collision_scene();
}

pub fn advance_cls_realtime(cls: &mut ClientRealtime, time: &Time<Real>) {
    cls.advance_listen(time.delta_secs());
}

pub fn advance_cg_frame_clock(frame: &FrameState, net: &mut NetState) {
    let was_started = net.frame_clock.started();
    let adopted_tick = net.last_adopted.next().map(|s| s.tick);

    let local_authority = frame.role.runs_authority().then_some(&net.authority_clock);
    let server_time = local_authority
        .map(|clock| ServerTime::from_ms(clock.time_ms))
        .or_else(|| adopted_tick.map(ServerTime::from_tick));
    if frame.role == RuntimeRole::Listen && net.game_active.0 && was_started {
        let server = net.authority_clock.time_ms;
        net.frame_clock.assign_server_time(
            server.wrapping_add(frame.time_fixed.overstep().as_millis() as i32),
        );
    } else if frame.role == RuntimeRole::Replay {
        if net.game_active.0
            && let Some(server) = server_time
        {
            net.frame_clock.assign_server_time(
                server
                    .ms()
                    .wrapping_add(AUTHORITY_MS)
                    .wrapping_add(net.client_clock.accumulator_ms as i32),
            );
        }
    } else if frame.role == RuntimeRole::Client {
        net.frame_clock
            .advance_remote(frame.time.delta_secs(), net.game_active.0, server_time);
    } else {
        net.frame_clock
            .advance_listen(frame.time.delta_secs(), net.game_active.0, server_time);
    }
    if net.frame_clock.started() && !was_started {
        net.game_join_census.latch(
            server_time.map(ServerTime::ms).unwrap_or(0),
            local_authority
                .map(|c| c.tick)
                .or_else(|| adopted_tick.map(|t| t.0))
                .unwrap_or(0),
            (frame.time.elapsed_secs() * 1000.0) as i32,
        );
    }
    net.client_prediction
        .get_mut()
        .0
        .predicted_error_mut()
        .sync_frame(&net.frame_clock);
}

pub(crate) fn select_timeline(frame: &mut FrameState, net: &NetState) {
    let Some(tick) = net.received_ticks.0.iter().rev().find(|tick| {
        net.last_adopted
            .next()
            .is_none_or(|old| tick.snapshot.tick.0 > old.tick.0)
    }) else {
        return;
    };
    let local = net.local_present_client.0;
    let snapshot = &tick.snapshot;
    let selected = if snapshot
        .meta
        .for_client(local)
        .is_some_and(|meta| meta.killcam_hud.is_some())
    {
        frame::Timeline::Killcam
    } else {
        frame::Timeline::Live
    };
    let rewind = net.last_adopted.next().is_some_and(|old| {
        snapshot.view_tick(local).0 < old.view_tick(local).0
            || snapshot.meta.world_objects.map_round_epoch != old.meta.world_objects.map_round_epoch
    });
    if frame.lifecycle.timeline != Some(selected) || rewind {
        perf::instant!("timeline_transition", "iw4l.sim", |ctx| {
            ctx.arg(
                "from",
                frame.lifecycle.timeline.unwrap_or(frame::Timeline::Live) as i64,
            );
            ctx.arg("to", selected as i64);
        });
        frame.lifecycle_requests.request_timeline(selected);
    }
}

pub fn receive_ticks(net: &mut NetState) {
    if net.udp_client_link.is_some() {
        let recv_result = net.udp_client_link.as_mut().unwrap().recv_ticks();
        match recv_result {
            Ok(ticks) => {
                for tick in ticks {
                    net.received_ticks.0.push_back(tick);
                }
            }
            Err(e) => {
                if net
                    .udp_client_link
                    .as_ref()
                    .unwrap()
                    .handshake_reject()
                    .is_some()
                {
                    diag::error!(Net, "udp recv: {e}");
                } else {
                    diag::warn!(Net, "udp recv: {e}");
                }
            }
        }
        let identity = net
            .master_bridge
            .as_ref()
            .map(|bridge| bridge.state().identity());
        let poll_res = {
            let link = net.udp_client_link.as_mut().unwrap();
            link.poll_accounts(
                identity,
                net.local_account.as_mut(),
                &net.client_level.schemas,
                Some(&net.account_save_receipt),
            )
        };
        if let Err(error) = poll_res {
            fail_reliable_inbound(net, &error);
        }
        let controls = net.udp_client_link.as_mut().unwrap().take_controls();
        for payload in controls {
            apply_reliable_inbound(net, &payload, |last_adopted, index| {
                last_adopted.sound_alias_name(index).is_some()
            });
        }
        let link = net.udp_client_link.as_ref().unwrap();
        if link.connection.is_some() && !net.join_link_connected {
            net.join_link_connected = true;
            diag::info!(
                Net,
                "udp client accepted as client {}",
                link.assigned_client.map(|c| c.0).unwrap_or(0)
            );
        }
        if let Some(id) = link.assigned_client
            && net.local_present_client.0 != id
        {
            net.local_present_client.0 = id;
            net.client_prediction.get_mut().0.set_local(id);
        }
        return;
    }
    if let Some(loopback) = net.listen_loopback.as_mut() {
        let mut drained = Vec::new();
        let outcome = loopback.recv_all(&mut drained);
        for tick in drained {
            net.received_ticks.0.push_back(tick);
        }
        if let Err(e) = outcome {
            diag::warn!(Net, "client_runtime: recv_all failed: {e}");
        }
    }
}

#[derive(Default)]
pub struct RemoteProxyState(pub RemoteProxy);

pub fn reconcile_prediction(frame: &FrameState, net: &mut NetState) {
    let role = frame.role;
    let local = net.local_present_client.0;
    let render_time_ms = (role != RuntimeRole::Replay && net.frame_clock.started()).then(|| {
        net.frame_clock
            .time()
            .saturating_add(net.frame_clock.frametime())
    });
    net.last_adopted.applied_this_frame = false;
    while let Some(mut tick) = net.received_ticks.0.pop_front() {
        if !collect_received_entity_events(
            net.last_adopted.next().map(|last| last.tick),
            local,
            &mut tick.snapshot,
            &mut net.pending_presented_entity_events,
        ) {
            continue;
        }
        perf::instant!("net_leg", "iw4l.sim", |ctx| {
            let (leg, key, bytes): (&str, u32, u32) = ("snap_adopt", tick.snapshot.tick.0, 0);
            ctx.arg("leg", leg);
            ctx.arg("key", i64::from(key));
            ctx.arg("bytes", i64::from(bytes));
        });
        let match_key = crate::signon::live_match_key(net.master_bridge.as_ref());
        let same_match = if match_key.is_none() {
            matches!(role, RuntimeRole::Listen | RuntimeRole::Replay)
        } else {
            tick.snapshot.meta.world_objects.map_round_epoch == match_key.match_epoch
        };
        if same_match {
            net.pending_accepted_impacts.0.extend(
                tick.snapshot
                    .meta
                    .pellet_fx
                    .iter()
                    .copied()
                    .map(|record| (tick.snapshot.tick, record)),
            );
            net.pending_pellet_fx.0.extend(
                tick.snapshot
                    .meta
                    .pellet_fx
                    .iter()
                    .filter(|record| {
                        role == RuntimeRole::Replay
                            || record.attacker != local.0 as i32
                            || u32::from(record.surf_type) == weapon_iw4::SURF_TYPE_FLESH
                    })
                    .copied(),
            );
        }
        let sound_aliases = &tick.snapshot.meta.sound_aliases;
        apply_reliable_inbound(net, &tick.frame.reliable, |_, index| {
            sim::name_in_occupied(sound_aliases, index).is_some()
        });
        let ack = tick.ack_for(local);
        if let Some(acked) = ack {
            net.pending_client_sends.clear_acknowledged(acked);
        }
        net.last_adopted.applied_this_frame = true;
        net.last_adopted.adopted_at = Some(std::time::Instant::now());
        if let Some(old_next) = net.last_adopted.next_snap.take() {
            net.last_adopted.snap = Some(old_next);
        }
        let snap = Arc::new(tick.snapshot);
        net.remote_proxy
            .0
            .push_arc(Arc::clone(&snap), render_time_ms);
        perf::instant!("net_leg", "iw4l.sim", |ctx| {
            let (leg, key, bytes): (&str, u32, u32) = (
                "proxy_delay",
                snap.tick.0,
                net.remote_proxy.0.delay_ms() as u32,
            );
            ctx.arg("leg", leg);
            ctx.arg("key", i64::from(key));
            ctx.arg("bytes", i64::from(bytes));
        });
        net.last_adopted.next_snap = Some(snap);
        let newest = !net.received_ticks.0.iter().any(|pending| {
            pending.snapshot.tick.0 > net.last_adopted.next().expect("next snapshot").tick.0
        });
        if newest {
            net.last_adopted.prediction_ack = ack;
            net.client_collision
                .0
                .adopt_snapshot(net.last_adopted.next().expect("next_snap just stored"));
        } else {
            net.client_prediction.get_mut().0.retire_acks(ack);
        }
        for cmd in tick.frame.svc_sounds {
            net.svc_local_sounds.push(crate::SvcLocalSound {
                stop: cmd.stop,
                index: cmd.index,
            });
        }
        for cmd in tick.frame.svc_card_slots {
            net.svc_card_slots.push(crate::SvcCardSlotCmd {
                client: cmd.client,
                slot: cmd.slot,
            });
        }
        for cmd in tick.frame.svc_hud_splashes {
            net.svc_hud_splashes.write(cmd);
        }
        for cmd in tick.frame.svc_game_notifies {
            net.push_game_notify(cmd);
        }
        for cmd in tick.frame.svc_open_menus {
            net.svc_open_menus.push(crate::SvcOpenMenuCmd {
                cs_index: cmd.cs_index,
            });
        }
        if let Some(cmd) = tick.frame.svc_scores {
            net.scoreboard.parsed = crate::parse_scoreboard_cmd(&cmd);
            net.scoreboard.cmd = Some(cmd);
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ReliableControlEvent(pub sim::SimEvent);

fn fail_reliable_inbound(net: &mut NetState, reason: &str) {
    net.action_inbox.clear();
    let match_key = crate::signon::live_match_key(net.master_bridge.as_ref());
    if let Some(bridge) = &net.master_bridge {
        bridge.fail(reason);
    }
    net.signon.set_phase(crate::SignonPhase::Failed(
        crate::SignonFailReason::Transport {
            source: reason.to_owned(),
            stage: crate::FailStage::Transport,
            match_key,
        },
    ));
}

fn apply_reliable_inbound(
    net: &mut NetState,
    payload: &crate::ReliablePayload,
    sound_ready: impl Fn(&LastAdoptedSnapshot, u8) -> bool,
) {
    if payload.dropped_oldest != 0 {
        fail_reliable_inbound(net, "ReliableControlOverflow: outcome unknown");
        return;
    }
    if let Some(reason) = payload.rows.iter().find_map(|(_, row)| {
        if let crate::ReliableRow::Failure(reason) = row {
            Some(reason)
        } else {
            None
        }
    }) {
        fail_reliable_inbound(net, reason);
        return;
    }
    let mut rows: Vec<&(u16, crate::ReliableRow)> = payload.rows.iter().collect();
    let cur_ack = net.client_reliable_ack.0;
    rows.sort_by_key(|(seq, _)| seq.wrapping_sub(cur_ack));
    for (seq, row) in rows {
        if !reliable_seq_after(*seq, net.client_reliable_ack.0) {
            continue;
        }
        match row {
            crate::ReliableRow::Failure(_) => unreachable!("terminal handled before sequence"),
            crate::ReliableRow::ScriptAudio(cmd) => {
                net.svc_script_audio
                    .write(crate::SvcScriptAudio(cmd.clone()));
            }
            crate::ReliableRow::Objective(cmd) => {
                net.svc_objectives.push(crate::SvcObjective(cmd.clone()));
            }
            crate::ReliableRow::Sound(cmd) => {
                if !sound_ready(&net.last_adopted, cmd.index) {
                    break;
                }
                net.svc_local_sounds.push(crate::SvcLocalSound {
                    stop: cmd.stop,
                    index: cmd.index,
                });
            }
            crate::ReliableRow::Card(cmd) => {
                net.svc_card_slots.push(crate::SvcCardSlotCmd {
                    client: cmd.client,
                    slot: cmd.slot,
                });
            }
            crate::ReliableRow::Menu(cmd) => {
                net.svc_open_menus.push(crate::SvcOpenMenuCmd {
                    cs_index: cmd.cs_index,
                });
            }
            crate::ReliableRow::Splash(cmd) => {
                net.svc_hud_splashes.write(cmd.clone());
            }
            crate::ReliableRow::Notify(cmd) => {
                net.push_game_notify(cmd.clone());
            }
            crate::ReliableRow::Scores(cmd) => {
                net.scoreboard.parsed = crate::parse_scoreboard_cmd(cmd);
                net.scoreboard.cmd = Some(cmd.clone());
            }
            crate::ReliableRow::Event(event) => {
                net.reliable_control_events
                    .write(ReliableControlEvent(*event));
            }
        }
        net.client_reliable_ack.0 = *seq;
    }
}

fn reliable_seq_after(a: u16, b: u16) -> bool {
    a != b && a.wrapping_sub(b) < 0x8000
}

pub(crate) fn apply_weapon_switch_requests(net: &mut NetState) {
    let time = net.frame_clock.time();
    for event in net
        .reliable_control_events
        .read(&mut net.weapon_switch_cursor)
    {
        if let sim::SimEvent::WeaponSwitchRequested { weapon } = event.0 {
            net.weapon_select.index = weapon;
            net.weapon_select.mapped_index = weapon;
            net.weapon_select.time = time;
        }
    }
}

fn use_reload_as_reload(
    actions: &mut ClientActionInput,
    cmd: &mut playerstate_iw4::UserCmd,
    ps: Option<&playerstate_iw4::PlayerState>,
) {
    use playerstate_iw4::buttons::{RELOAD, USE_RELOAD};
    let down = cmd.buttons & USE_RELOAD != 0;
    let now = actions.now_msec;
    let item = ps
        .filter(|ps| ps.cursor_hint != 0)
        .map(|ps| ps.cursor_hint_ent_index);
    if down {
        if !actions.use_reload_down {
            actions.use_reload_over_item = item.map(|ent| (now, ent));
        }
        if actions.use_reload_over_item.is_none() && item.is_none() {
            cmd.buttons |= RELOAD;
        }
    } else if let Some((since, ent)) = actions.use_reload_over_item.take()
        && now.wrapping_sub(since) < sim::ITEM_USE_HOLD_MS
        && item == Some(ent)
    {
        cmd.buttons |= RELOAD;
    }
    actions.use_reload_down = down;
}

struct InputFrameTimes {
    key_frame_msec: u32,
    key_now_msec: i32,
    client_frame_secs: f32,
    game_msec: i32,
}

pub fn sample_client_input(frame: &FrameState, net: &mut NetState) {
    let local_id = net.local_present_client.0;
    let enabled = net.authority_input_gate.local_cmds_enabled
        && !net
            .authority_world
            .as_ref()
            .is_some_and(|a| a.0.input_program_owns(local_id));
    if !enabled {
        net.client_cmd_template.ready = false;
        net.action_input.client.weapon_cycles.clear();
        net.action_input.client.action_slots.clear();
        net.action_input.client.command_notifications.clear();
        return;
    }
    for command in std::mem::take(&mut net.action_input.client.command_notifications) {
        if let Err(error) = net
            .action_inbox
            .push(local_id, sim::ClientAction::InputCommand { command })
        {
            diag::warn!(Net, "input command notification: not queued — {error}");
        }
    }
    let times = InputFrameTimes {
        key_frame_msec: key_frame_msec(frame.time_real.delta_secs()),
        key_now_msec: frame_time_msec(frame.time_real.elapsed_secs()),
        client_frame_secs: net.client_realtime.frametime_secs(),
        game_msec: net.frame_clock.time(),
    };
    net.action_input.frame_msec = times.key_frame_msec;
    net.action_input.now_msec = times.key_now_msec;
    let ps = net
        .client_prediction
        .0
        .predicted_local()
        .or_else(|| net.presented.player(local_id))
        .copied();
    let snapshot_meta = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(local_id));

    let frozen = ps.is_some_and(|ps| (ps.pm_flags & 0x800) != 0)
        || snapshot_meta.is_none_or(|meta| meta.controls.frozen);

    if frozen {
        net.action_input.mouse_x = 0.0;
        net.action_input.mouse_y = 0.0;
        net.action_input.pad_move = [0.0; 2];
        net.action_input.pad_look = [0.0; 2];
    }
    if let Some(ps) = ps.as_ref() {
        let world = &net.client_collision.0;
        let eye = [
            ps.origin[0],
            ps.origin[1],
            ps.origin[2] + ps.view_height_current,
        ];
        let visible = |point: [f32; 3]| {
            let hit =
                world.trace_world(eye, point, [0.0; 3], [0.0; 3], hud_iw4::OVERHEAD_TRACE_MASK);
            hit.fraction >= 1.0 && hit.startsolid == 0
        };
        let angles = [
            net.look_state.angles[0] as f32 / input_iw4::ANGLE2SHORT,
            net.look_state.angles[1] as f32 / input_iw4::ANGLE2SHORT,
        ];
        let (sp, cp) = angles[0].to_radians().sin_cos();
        let (sy, cy) = angles[1].to_radians().sin_cos();
        let forward = [cp * cy, cp * sy, -sp];
        let in_front = |origin: [f32; 3], radius: f32| {
            let d = [
                origin[0] - ps.origin[0],
                origin[1] - ps.origin[1],
                origin[2] - ps.origin[2],
            ];
            d[0] * forward[0] + d[1] * forward[1] + d[2] * forward[2] + radius >= 0.0
        };
        let mut targets: Vec<crate::client::pad_aim::AimTarget> = Vec::new();
        if net.action_input.pad_aim_assist > 0 {
            const RADIUS: f32 = 10.0;
            let snapshot = net.presented.snapshot();
            let team = |id: sim::ClientId| {
                snapshot
                    .and_then(|s| s.meta.for_client(id))
                    .map(|m| m.client_state_team)
            };
            let teams = snapshot.is_some_and(|s| s.meta.kind.is_team());
            let mine = team(local_id);
            for id in snapshot
                .into_iter()
                .flat_map(|s| s.players.iter().map(|(id, _)| *id))
            {
                if id == local_id || (teams && team(id) == mine) {
                    continue;
                }
                let Some(other) = net.presented.player(id).filter(|o| o.pm_type == 0) else {
                    continue;
                };
                let o = other.origin;
                let head = [o[0], o[1], o[2] + other.view_height_current];
                if !in_front(o, RADIUS) || !visible(head) {
                    continue;
                }
                let top = other.view_height_current + 8.0;
                targets.push(crate::client::pad_aim::AimTarget {
                    key: u64::from(id.0),
                    mins: [o[0] - RADIUS, o[1] - RADIUS, o[2]],
                    maxs: [o[0] + RADIUS, o[1] + RADIUS, o[2] + top],
                    aim: [o[0], o[1], o[2] + top * 0.75],
                    velocity: other.velocity,
                });
            }
        }
        let ranges = net
            .client_level
            .content
            .weapon_combat_row(playerstate_iw4::get_viewmodel_weapon_index(ps))
            .map_or(weapon_iw4::AimAssistRanges::NONE, |facts| facts.aim_assist);
        let view = crate::client::pad_aim::AimView {
            eye,
            angles,
            velocity: ps.velocity,
            ads_lerp: ps.f_weapon_pos_frac,
            fov_scale: net.action_input.fov_scale.max(0.01),
            ranges,
            dt: times.client_frame_secs,
        };
        let ads = net.action_input.client.using_ads || net.action_input.client.kb.speed.active;
        crate::client::pad_aim::pad_look_frame(&mut net.action_input, &view, &targets, ads);
    } else {
        net.action_input.pad_look_delta = [0.0; 2];
    }
    if frozen {
        net.action_input.pad_look_delta = [0.0; 2];
    }
    let choose_direction = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(local_id))
        .and_then(|meta| meta.location_selection.as_ref())
        .map(|selection| selection.choose_direction);
    let location_input = choose_direction.is_some().then(|| {
        let mouse = (net.action_input.mouse_x, net.action_input.mouse_y);
        let pad = LocationPad::capture(&net.action_input);
        net.action_input.mouse_x = 0.0;
        net.action_input.mouse_y = 0.0;
        net.action_input.pad_look_delta = [0.0; 2];
        net.action_input.pad_move = [0.0; 2];
        net.action_input.pad_turn_rate = [0.0; 2];
        net.action_input.pad_lockon = None;
        net.action_input.pad_autoaim = None;
        (mouse, pad)
    });
    let remote_mouse = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(local_id))
        .and_then(|meta| meta.remote_missile)
        .filter(|link| link.unlink_at_ms.is_none())
        .map(|_| {
            let mouse = (net.action_input.mouse_x, net.action_input.mouse_y);
            net.action_input.mouse_x = 0.0;
            net.action_input.mouse_y = 0.0;
            net.action_input.pad_look_delta = [0.0; 2];
            mouse
        });
    let look_state = ps
        .as_ref()
        .zip(net.presented.shellshock(local_id))
        .map(|(ps, shock)| {
            hud_iw4::update_shellshock_look_control(
                times.game_msec,
                ps.shellshock_time,
                ps.shellshock_duration,
                shock.look,
            )
        })
        .unwrap_or(hud_iw4::ShellshockLookState {
            sensitivity: 1.0,
            max_pitch_speed: 0.0,
            max_yaw_speed: 0.0,
        });
    net.action_input.shellshock_look_scale = look_state.sensitivity;
    net.action_input.cgame_max_pitch_speed = look_state.max_pitch_speed;
    net.action_input.cgame_max_yaw_speed = look_state.max_yaw_speed;
    let now_msec = net.action_input.now_msec;
    let frame_msec = net.action_input.frame_msec;
    let cl_yawspeed = net.action_input.cl_yawspeed;
    let max_pitch = net.action_input.cgame_max_pitch_speed;
    let max_yaw = net.action_input.cgame_max_yaw_speed;
    net.look_state.accumulate_keyboard(
        &mut net.action_input.client.kb,
        AdjustAnglesInput {
            dt: times.client_frame_secs,
            now_msec,
            frame_msec,
            cl_yawspeed,
            cl_pitchspeed: CL_PITCHSPEED_DEFAULT,
            cl_anglespeedkey: CL_ANGLESPEEDKEY_DEFAULT,
            cgame_max_yaw_speed: max_yaw,
            cgame_max_pitch_speed: max_pitch,
            frozen,
        },
    );
    if std::mem::take(&mut net.action_input.client.center_view)
        && let Some(ps) = ps.as_ref()
    {
        net.look_state.angles[0] = (-ps.delta_angles[0] * input_iw4::ANGLE2SHORT) as i32;
    }
    let ps_weapon = ps.map(|ps| ps.weapon).unwrap_or(0);
    let life_sequence = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(local_id))
        .map(|meta| meta.life_sequence.0)
        .unwrap_or(0);
    if net.action_input.stance_life != Some(life_sequence) {
        net.action_input.client.stance_latch = 0;
        net.action_input.stance_life = Some(life_sequence);
        net.action_input.stance_event_sequence = ps.map_or(0, |ps| ps.event_sequence);
    } else if let Some(ps) = ps.as_ref() {
        let pending = ps
            .event_sequence
            .wrapping_sub(net.action_input.stance_event_sequence);
        if pending > 0 {
            let events = [ps.events_0, ps.events_1, ps.events_2, ps.events_3];
            for age in (0..pending.min(4)).rev() {
                let seq = ps.event_sequence.wrapping_sub(1 + age);
                match EntityEventKind(events[(seq & 3) as usize]) {
                    EntityEventKind::STANCE_FORCE_STAND => net.action_input.client.stance_latch = 0,
                    EntityEventKind::STANCE_FORCE_CROUCH => {
                        net.action_input.client.stance_latch =
                            playerstate_iw4::buttons::CROUCH as i32;
                    }
                    EntityEventKind::STANCE_FORCE_PRONE => {
                        net.action_input.client.stance_latch =
                            playerstate_iw4::buttons::PRONE as i32;
                    }
                    _ => {}
                }
            }
            net.action_input.stance_event_sequence = ps.event_sequence;
        }
    }
    follow_held_weapon_select(
        &mut net.weapon_select,
        ps_weapon,
        life_sequence,
        times.game_msec,
    );
    if let Some(ps) = ps.as_ref()
        && let Some(snapshot) = net.presented.snapshot()
    {
        let mut selected = None;
        let last_seen = net.weapon_select.pickup_seq;
        for item in &snapshot.meta.item_pickups {
            if item.seq <= last_seen || item.picker != local_id.0 as i32 {
                continue;
            }
            net.weapon_select.pickup_seq = net.weapon_select.pickup_seq.max(item.seq);
            if ps.weapons.contains(&(item.weapon as i32))
                && !net
                    .client_level
                    .content
                    .equipment_facts_for(item.weapon)
                    .is_some_and(|facts| facts.is_offhand())
                && selected.is_none_or(|(seq, _)| item.seq > seq)
            {
                selected = Some((item.seq, item.weapon));
            }
        }
        if let Some((_, weapon)) = selected {
            net.weapon_select.index = weapon;
            net.weapon_select.mapped_index = weapon;
            net.weapon_select.time = times.game_msec;
        }
    }
    if let Some(ps) = ps.as_ref()
        && net.weapon_select.index == ps.weapon
    {
        net.weapon_select.mapped_index = if net
            .client_level
            .content
            .weapon_combat_row(ps.weapon)
            .is_some_and(|facts| facts.inventory_type == 3)
        {
            ps.weapon_primary
        } else {
            ps.weapon
        };
    }
    let slots = std::mem::take(&mut net.action_input.client.action_slots);
    for &slot in &slots {
        let action = sim::ClientAction::ActionSlot { slot: slot as u8 };
        if let Err(error) = net.action_inbox.push(local_id, action) {
            diag::warn!(Net, "action_slot: not queued — {error}");
        }
    }
    if let Some(ps) = ps.as_ref().filter(|_| !frozen) {
        for slot in slots {
            if !input_iw4::weapon_select::weapon_cycle_allowed(
                ps,
                times.game_msec,
                net.weapon_select.time,
                0,
                0,
            ) {
                continue;
            }
            let target = match ps.action_slot_type.get(slot).copied() {
                Some(1) => ps.action_slot_param[slot].max(0) as u32,
                Some(2) => match net
                    .client_level
                    .content
                    .weapon_combat_row(net.weapon_select.index)
                {
                    Some(facts) if facts.inventory_type == 3 => net.weapon_select.mapped_index,
                    Some(facts) => facts.alternate_weapon,
                    None => 0,
                },
                _ => 0,
            };
            if target == 0 {
                continue;
            }
            let parent = if ps.weapons.contains(&(target as i32)) {
                target
            } else {
                net.weapon_select.mapped_index
            };
            let owned = ps.weapons.contains(&(parent as i32))
                && (parent == target
                    || net
                        .client_level
                        .content
                        .weapon_combat_row(parent)
                        .is_some_and(|f| f.alternate_weapon == target));
            if !owned {
                continue;
            }
            net.weapon_select.index = target;
            net.weapon_select.mapped_index = parent;
            net.weapon_select.time = times.game_msec;
            input_iw4::set_ads(&mut net.action_input.client, false);
        }
    }
    let cycles = std::mem::take(&mut net.action_input.client.weapon_cycles);
    let in_killcam = frame.view_subject.in_killcam();
    if let Some(ps) = ps.as_ref() {
        for next in cycles {
            if next
                && gamemode_iw4::copycat_weapnext_bind_active(ps.pm_type, in_killcam)
                && let Err(error) = net
                    .action_inbox
                    .push(local_id, sim::ClientAction::UseCopycat)
            {
                diag::warn!(Net, "use_copycat: not queued — {error}");
            }
            cycle_weapon_select(
                &mut net.weapon_select,
                &mut net.action_input.client,
                ps,
                &net.client_level.content,
                times.game_msec,
                next,
            );
        }
    }
    net.action_input.client.airborne =
        ps.is_some_and(|ps| ps.ground_entity_num == playerstate_iw4::ENTITYNUM_NONE);
    let mut cmd = build_usercmd(&mut net.action_input, &net.look_state, 0);
    use_reload_as_reload(&mut net.action_input, &mut cmd, ps.as_ref());
    net.look_state.angles = cmd.angles;
    if !frozen
        && net.viewweapon_aim.live
        && ps.is_some_and(|ps| {
            net.viewweapon_aim.weapon == playerstate_iw4::get_viewmodel_weapon_index(&ps)
        })
    {
        cmd.gun_angle_offset = net.viewweapon_aim.angle_offset;
    }
    if let Some((mouse_x, mouse_y)) = remote_mouse {
        cmd.remote_control = remote_control_axes(&net.action_input, mouse_x, mouse_y);
        cmd.buttons |= playerstate_iw4::buttons::REMOTE_CONTROL;
    }

    cmd.weapon = net.weapon_select.index as u16;
    cmd.weapon_mapped = net.weapon_select.mapped_index as u16;
    if let Some(loadout) = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(local_id))
        .and_then(|meta| meta.loadout.as_ref())
    {
        if net.action_input.client.kb.frag.active || net.action_input.client.kb.frag.was_pressed {
            cmd.off_hand_index = loadout.lethal as u16;
        } else if net.action_input.client.kb.smoke.active
            || net.action_input.client.kb.smoke.was_pressed
        {
            cmd.off_hand_index = loadout.tactical as u16;
        }
    }
    match location_input {
        Some((mouse, pad)) => {
            let held = cmd.buttons;
            let directing =
                choose_direction == Some(true) && held & playerstate_iw4::buttons::ADS != 0;
            let cancel = if choose_direction == Some(true) {
                playerstate_iw4::buttons::MELEE_CHARGE
            } else {
                playerstate_iw4::buttons::ADS | playerstate_iw4::buttons::MELEE_CHARGE
            };
            cmd.selected_location = net.location_cursor.step(
                net.action_input.sensitivity,
                mouse,
                pad,
                times.client_frame_secs,
                choose_direction == Some(true),
                directing,
            );
            if choose_direction != Some(true) {
                cmd.selected_location[2] = 0;
            }
            cmd.buttons &= playerstate_iw4::buttons::CROUCH | playerstate_iw4::buttons::PRONE;
            if held & playerstate_iw4::buttons::ATTACK != 0 {
                cmd.buttons |= playerstate_iw4::buttons::LOCATION_SELECT;
            } else if held & cancel != 0 {
                cmd.buttons |= playerstate_iw4::buttons::LOCATION_CANCEL;
            }
        }
        None => net.location_cursor = LocationCursor::default(),
    }
    if cmd.buttons & playerstate_iw4::buttons::MELEE_CHARGE != 0
        && let (Some(ps), Some(snapshot)) = (ps.as_ref(), net.presented.snapshot())
        && let Some((yaw, dist)) =
            melee_charge_target(ps, local_id, snapshot, &net.client_collision.0)
    {
        cmd.melee_charge_yaw = yaw;
        cmd.melee_charge_dist = dist;
    }
    net.client_cmd_template.cmd = cmd;
    net.client_cmd_template.ready = true;
}

const AIM_AUTOMELEE_RANGE: f32 = 128.0;
const MELEE_REGION_TAN_X: f32 = 0.849 * 0.5;
const MELEE_REGION_TAN_Y: f32 = 0.478 * 0.5;
fn melee_charge_target(
    ps: &playerstate_iw4::PlayerState,
    local: sim::ClientId,
    snapshot: &Snapshot,
    world: &sim::CollisionScene,
) -> Option<(f32, u8)> {
    if ps.pm_flags & playerstate_iw4::pm_flags::PRONE != 0 {
        return None;
    }
    let local_team = snapshot.meta.for_client(local)?.client_state_team;
    let range = if ps.perks[1] & playerstate_iw4::PERK1_EXTENDEDMELEE != 0 {
        playerstate_iw4::EXTENDED_MELEE_TARGET_RANGE
    } else {
        AIM_AUTOMELEE_RANGE
    };
    let eye = [
        ps.origin[0],
        ps.origin[1],
        ps.origin[2] + ps.view_height_current,
    ];
    let (forward, right, up) = math_iw4::angle_vectors(ps.viewangles);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let mut best: Option<(f32, [f32; 3])> = None;
    for (id, other) in &snapshot.players {
        if *id == local || other.pm_type > 1 {
            continue;
        }
        let Some(meta) = snapshot.meta.for_client(*id) else {
            continue;
        };
        if meta.lifecycle != sim::ClientLifecycle::Alive
            || meta.client_state_team == 3
            || (local_team != 0 && meta.client_state_team == local_team)
        {
            continue;
        }
        let delta = [
            other.origin[0] - ps.origin[0],
            other.origin[1] - ps.origin[1],
            other.origin[2] - ps.origin[2],
        ];
        if dot(delta, delta) > range * range {
            continue;
        }
        let center = [other.origin[0], other.origin[1], other.origin[2] + 36.0];
        let to = [center[0] - eye[0], center[1] - eye[1], center[2] - eye[2]];
        let depth = dot(to, forward);
        if depth <= 1.0 {
            continue;
        }
        let x = dot(to, right) / depth;
        let y = dot(to, up) / depth;
        if x.abs() - 15.0 / depth > MELEE_REGION_TAN_X
            || y.abs() - 36.0 / depth > MELEE_REGION_TAN_Y
        {
            continue;
        }
        let crosshair = x * x + y * y;
        if best.is_some_and(|(b, _)| b <= crosshair) {
            continue;
        }
        let hit = world.trace_static_world(eye, center, [0.0; 3], [0.0; 3], sim::MASK_SHOT);
        if hit.fraction < 1.0 {
            continue;
        }
        best = Some((crosshair, delta));
    }
    let (_, delta) = best?;
    let dist = dot(delta, delta).sqrt();
    if dist <= movement_iw4::MELEE_CHARGE_PLAYER_MELEE_RANGE_DEFAULT {
        return None;
    }
    Some((math_iw4::vec_to_yaw(delta[0], delta[1]), dist as u8))
}

/// `yaw` is counterclockwise from map up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocationCursor {
    pub at: [f32; 2],
    pub aim: [f32; 2],
    pub yaw: f32,
    pub directing: bool,
}

impl Default for LocationCursor {
    fn default() -> Self {
        Self {
            at: [0.5, 0.5],
            aim: [0.5, 0.5],
            yaw: 0.0,
            directing: false,
        }
    }
}

const LOCATION_CURSOR_SPEED: f32 = 0.6;

const LOCATION_PAD_SPEED: f32 = 0.6;

const LOCATION_PAD_AIM_DEFLECTION: f32 = 0.5;

#[derive(Clone, Copy, Debug)]
struct LocationPad {
    movement: [f32; 2],
    look: [f32; 2],
    look_deflection: f32,
}

impl LocationPad {
    fn capture(input: &ClientActionInput) -> Self {
        let up = if input.pad_invert {
            -input.pad_look[1]
        } else {
            input.pad_look[1]
        };
        Self {
            movement: input.pad_move,
            look: [input.pad_look[0], up],
            look_deflection: input.pad_deflection,
        }
    }
}

impl LocationCursor {
    fn step(
        &mut self,
        sensitivity: f32,
        mouse: (f32, f32),
        pad: LocationPad,
        dt: f32,
        choose_direction: bool,
        directing: bool,
    ) -> [u8; 3] {
        let (mouse_x, mouse_y) = mouse;
        let scale = LOCATION_CURSOR_SPEED * sensitivity * 0.002;
        let further = |a: f32, b: f32| if a.abs() >= b.abs() { a } else { b };
        let (right, up) = if choose_direction {
            (pad.movement[1], pad.movement[0])
        } else {
            (
                further(pad.look[0], pad.movement[1]),
                further(pad.look[1], pad.movement[0]),
            )
        };
        let pad_step = LOCATION_PAD_SPEED * dt.clamp(0.0, 0.1);
        let moved = [
            mouse_x * scale + right * pad_step,
            mouse_y * scale - up * pad_step,
        ];
        self.directing = directing;
        if directing {
            self.aim = [
                (self.aim[0] + moved[0]).clamp(0.0, 1.0),
                (self.aim[1] + moved[1]).clamp(0.0, 1.0),
            ];
            let d = [self.aim[0] - self.at[0], self.aim[1] - self.at[1]];
            if d[0] != 0.0 || d[1] != 0.0 {
                self.yaw = (-d[0]).atan2(-d[1]).to_degrees().rem_euclid(360.0);
            }
        } else {
            self.at = [
                (self.at[0] + moved[0]).clamp(0.0, 1.0),
                (self.at[1] + moved[1]).clamp(0.0, 1.0),
            ];
            self.aim = self.at;
            if choose_direction
                && pad.look_deflection >= LOCATION_PAD_AIM_DEFLECTION
                && (pad.look[0] != 0.0 || pad.look[1] != 0.0)
            {
                self.yaw = (-pad.look[0])
                    .atan2(pad.look[1])
                    .to_degrees()
                    .rem_euclid(360.0);
            }
        }
        let byte = |v: f32| ((v * 255.0 - 128.0).round() as i32).clamp(-128, 127) as i8 as u8;
        let yaw = (self.yaw * (256.0 / 360.0)).round() as i32 as u8;
        [byte(self.at[0]), byte(self.at[1]), yaw]
    }
}

/// A stall is a stretch in which the authority acked none of the local client's
/// commands. Both measures of one — the age of the oldest command still waiting
/// to be acked, and the command time spanned by the unacknowledged history — are
/// wall-clock spans, so a single long frame fills either on its own — which is
/// why one stall is not a failure.
pub const BACKLOG_STALL_MS: i32 = 1000;

/// How many stalls the link may take before the session is failed for real. A
/// hitch costs one and is recovered from; an authority that has genuinely gone
/// away keeps earning them and fails once they add up.
pub const BACKLOG_STALLS_BEFORE_FAIL: u32 =
    (master_protocol::SESSION_IDLE.as_millis() / BACKLOG_STALL_MS as u128) as u32 - 1;

#[derive(Debug, Default)]
pub struct BacklogStalls {
    counted: u32,

    acks_at_last: u64,

    last_ms: Option<i32>,
}

impl BacklogStalls {
    /// Count a stall, at most one per `BACKLOG_STALL_MS` and only while the
    /// authority has acked nothing since the last one. `None` means the caller
    /// has already acted on the stall still in progress.
    fn note(&mut self, now_ms: i32, acks: u64) -> Option<u32> {
        if acks != self.acks_at_last {
            self.acks_at_last = acks;
            self.counted = 0;
            self.last_ms = Some(now_ms);
            return None;
        }
        if self
            .last_ms
            .is_some_and(|last| now_ms.saturating_sub(last) < BACKLOG_STALL_MS)
        {
            return None;
        }
        self.last_ms = Some(now_ms);
        self.counted = self.counted.saturating_add(1);
        Some(self.counted)
    }

    fn clear(&mut self) {
        *self = Self::default();
    }
}

pub fn enforce_client_work_limits(net: &mut NetState) {
    if net.signon.phase.is_failed() {
        return;
    }
    let oldest = net
        .pending_client_sends
        .iter()
        .next()
        .map(|(_, cmd, _)| cmd.server_time);
    let duration = queued_command_duration(
        net.client_prediction
            .0
            .history()
            .iter()
            .map(|row| row.cmd.server_time),
    );
    let stalled = oldest
        .is_some_and(|oldest| net.frame_clock.time().saturating_sub(oldest) > BACKLOG_STALL_MS)
        || duration > BACKLOG_STALL_MS;
    let stall = if stalled {
        net.backlog_stalls.note(
            net.client_realtime.realtime(),
            net.pending_client_sends
                .acknowledged
                .map_or(0, |seq| u64::from(seq.0)),
        )
    } else {
        net.backlog_stalls.clear();
        None
    };
    let reason = if stall.is_some_and(|counted| counted >= BACKLOG_STALLS_BEFORE_FAIL) {
        Some("InputBacklogExceeded")
    } else {
        None
    };
    let Some(reason) = reason else {
        if let Some(counted) = stall {
            diag::warn!(
                Net,
                "input backlog: no authority ack in {BACKLOG_STALL_MS} ms \
                 (stall {counted}/{BACKLOG_STALLS_BEFORE_FAIL})"
            );
        }
        return;
    };
    net.client_prediction.get_mut().0.disarm();
    let match_key = crate::signon::live_match_key(net.master_bridge.as_ref());
    if let Some(bridge) = net.master_bridge.as_ref() {
        bridge.fail(reason);
    }
    net.signon.set_phase(crate::SignonPhase::Failed(
        crate::SignonFailReason::Transport {
            source: reason.to_owned(),
            stage: crate::FailStage::Transport,
            match_key,
        },
    ));
}

fn queued_command_duration(times: impl IntoIterator<Item = i32>) -> i32 {
    let mut previous = None;
    let mut duration = 0i32;
    for time in times {
        if let Some(previous) = previous {
            duration = duration.saturating_add(time.saturating_sub(previous).max(0));
        }
        previous = Some(time);
    }
    duration
}

fn build_prediction_scene<'a>(
    level: &'a ClientLevel,
    collision: &'a ClientCollision,
    slots: &'a mut crate::CEntitySlots,
    snapshot: Option<&Snapshot>,
) -> crate::client::prediction_scene::PredictionScene<'a> {
    let bodies = crate::client::prediction_scene::player_bodies(slots, snapshot);
    crate::client::prediction_scene::PredictionScene {
        level,
        collision: &collision.0,
        bodies,
        items: slots
            .iter_entries_mut()
            .filter_map(|entry| entry.predicted_item.as_mut())
            .collect(),
    }
}

pub fn predict_local_move(frame: &FrameState, net: &mut NetState) {
    if frame.role != RuntimeRole::Replay {
        let _tick = net.client_clock.tick(frame.time.delta_secs() * 1000.0);
    }
    if !net.authority_input_gate.local_cmds_enabled
        || !net.client_prediction.0.is_armed()
        || !net.client_cmd_template.ready
        || !net.frame_clock.started()
        || !net
            .pending_client_sends
            .has_command_capacity(net.frame_clock.time())
    {
        return;
    }

    let msec = net.client_realtime.frametime();
    if msec <= 0 {
        return;
    }

    let sample = net.remote_proxy.0.shot_sample(net.frame_clock.time());
    let mut scene = build_prediction_scene(
        &net.client_level,
        &net.client_collision,
        &mut net.centity_slots,
        net.last_adopted.next(),
    );
    let generated = net.client_prediction.get_mut().0.predict(
        net.client_cmd_template.cmd,
        ServerTime::from_ms(net.frame_clock.time()),
        &mut scene,
    );
    if let Some((seq, cmd)) = generated {
        net.action_input.consume_edges();
        net.local_command_capture
            .push(net.client_prediction.0.local(), seq, cmd, sample);
        net.pending_client_sends.push(seq, cmd, sample);
    }
}

pub fn flush_bootstrap_applied(net: &mut NetState) {
    if net.defer_bootstrap_applied.0 {
        return;
    }
    if !net.last_adopted.applied_this_frame {
        return;
    }
    if let Some(link) = net.udp_client_link.as_mut() {
        link.flush_applied_after_adopt();
    }
}

pub fn send_pending_commands(net: &mut NetState) {
    let pending = &net.pending_client_sends;
    let local = net.local_present_client;
    let reliable_ack = net.client_reliable_ack;
    let cls = &net.client_realtime;
    if let Some(link) = net.udp_client_link.as_mut() {
        if link.connection.is_none() || !link.has_entered_match() {
            return;
        }

        net.action_inbox.ack(link.action_ack());
        let actions = net.action_inbox.pending();
        let now_ms = cls.realtime();
        let newest = pending.newest_seq();
        let gameplay_due = net.gameplay_send_pacer.gameplay_due(now_ms, newest);

        let ack_due = reliable_ack.0 != net.gameplay_send_pacer.last_sent_ack;
        let control_due = ack_due
            || (!actions.is_empty()
                && net
                    .gameplay_send_pacer
                    .last_control_ms
                    .is_none_or(|last| now_ms.saturating_sub(last) >= GAMEPLAY_SEND_INTERVAL_MS));
        if !gameplay_due && !control_due {
            return;
        }

        let (cmds, retry_cursor) = if gameplay_due {
            net.gameplay_send_pacer.command_window(pending)
        } else {
            (Vec::new(), None)
        };
        let window = &cmds;
        if let Err(e) = link.send_commands(window, actions, reliable_ack.0) {
            diag::warn!(Net, "udp send cmds: {e}");
            return;
        }
        if gameplay_due {
            net.gameplay_send_pacer
                .note_sent(now_ms, newest, reliable_ack.0);
            net.gameplay_send_pacer.retry_cursor = retry_cursor;
        } else {
            net.gameplay_send_pacer.last_sent_ack = reliable_ack.0;
        }
        if control_due {
            net.gameplay_send_pacer.last_control_ms = Some(now_ms);
        }
        return;
    }

    if !net
        .gameplay_send_pacer
        .gameplay_due(cls.realtime(), pending.newest_seq())
    {
        return;
    }
    net.gameplay_send_pacer
        .note_sent(cls.realtime(), pending.newest_seq(), reliable_ack.0);
    for (seq, cmd, sample) in pending.iter().copied() {
        net.cmd_inbox.push(local.0, Some(seq), cmd, Some(sample));
    }
}

pub const MAX_GAMEPLAY_SENDS_PER_SEC: i32 = 60;

pub const GAMEPLAY_SEND_INTERVAL_MS: i32 =
    (1000 + MAX_GAMEPLAY_SENDS_PER_SEC - 1) / MAX_GAMEPLAY_SENDS_PER_SEC;

#[derive(Debug, Default)]
pub struct GameplaySendPacer {
    last_send_ms: Option<i32>,

    last_sent_seq: Option<CmdSeq>,

    retry_cursor: Option<CmdSeq>,

    last_sent_ack: u16,

    last_control_ms: Option<i32>,
}

impl GameplaySendPacer {
    fn command_window(
        &self,
        pending: &PendingClientSends,
    ) -> (
        Vec<(CmdSeq, UserCmd, sim::ShotSampleProvenance)>,
        Option<CmdSeq>,
    ) {
        let (mut fresh, retries): (Vec<_>, Vec<_>) = pending
            .iter()
            .copied()
            .partition(|(seq, _, _)| self.last_sent_seq.is_none_or(|last| *seq > last));
        let mut cursor = self.retry_cursor;
        // Repeat the oldest command on every send to unblock the ordered stream,
        // plus a small rotating window. A full 16-command repeat at 60 Hz floods
        // high-latency links with commands that are already in flight.
        if let Some(oldest) = retries.first() {
            fresh.push(*oldest);
            let rotating = &retries[1..];
            if !rotating.is_empty() {
                let start = rotating
                    .iter()
                    .position(|(seq, _, _)| cursor.is_none_or(|last| *seq > last))
                    .unwrap_or(0);
                for row in rotating
                    .iter()
                    .cycle()
                    .skip(start)
                    .take(rotating.len().min(3))
                {
                    cursor = Some(row.0);
                    fresh.push(*row);
                }
            }
        }
        fresh.sort_by_key(|(seq, _, _)| *seq);
        (fresh, cursor)
    }

    fn gameplay_due(&self, now_ms: i32, newest: Option<CmdSeq>) -> bool {
        if newest.is_none() {
            return false;
        }
        match self.last_send_ms {
            None => true,
            Some(last) => now_ms.saturating_sub(last) >= GAMEPLAY_SEND_INTERVAL_MS,
        }
    }

    fn note_sent(&mut self, now_ms: i32, newest: Option<CmdSeq>, ack: u16) {
        self.last_send_ms = Some(now_ms);
        self.last_sent_seq = newest;
        self.last_sent_ack = ack;
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ClientReliableAck(pub u16);

pub fn publish_presented(frame: &FrameState, net: &mut NetState) {
    let publish_started = std::time::Instant::now();
    publish_presented_inner(frame, net);
    net.update_phase_census.publish_presented_ms =
        Some(publish_started.elapsed().as_secs_f32() * 1000.0);
}

fn publish_presented_inner(frame: &FrameState, net: &mut NetState) {
    let role = frame.role;
    let local = net.local_present_client.0;
    if frame.lifecycle.scope != frame::MatchScope::Live {
        net.presented.clear();
        net.present_local_census = PresentLocalCensus {
            choice: Some("no_next"),
            snapshot_delta_time: None,
            predicted_delta_time: net
                .client_prediction
                .0
                .predicted_local()
                .map(|ps| ps.delta_time),
        };
        return;
    }
    let Some(snap_arc) = net.last_adopted.next_snap.clone() else {
        net.present_local_census = PresentLocalCensus {
            choice: Some("no_next"),
            snapshot_delta_time: None,
            predicted_delta_time: net
                .client_prediction
                .0
                .predicted_local()
                .map(|ps| ps.delta_time),
        };
        return;
    };
    let archived = snap_arc
        .players
        .iter()
        .any(|(id, ps)| *id == local && !ps.is_live_frame());
    let snap_arc = if archived {
        net.remote_proxy
            .0
            .snapshot_at(local, net.frame_clock.time())
            .unwrap_or(snap_arc)
    } else {
        snap_arc
    };
    let snapshot = snap_arc.as_ref();
    let snapshot_local = snapshot
        .players
        .iter()
        .find(|(id, _)| *id == local)
        .map(|(_, ps)| ps);
    let predicted_ps = net.client_prediction.0.predicted_local().copied();
    let previous = net.presented.player(local).copied();
    let armed = role != RuntimeRole::Replay && net.client_prediction.0.is_armed();
    let body_time_ms = if role == RuntimeRole::Replay {
        snapshot.tick.0 as i32 * AUTHORITY_MS - AUTHORITY_MS
            + net.client_clock.accumulator_ms as i32
    } else if archived {
        net.frame_clock
            .time()
            .saturating_sub(net.remote_proxy.0.delay_ms())
    } else {
        net.frame_clock.time().saturating_sub(AUTHORITY_MS)
    };
    let interpolation_previous = net
        .last_adopted
        .snap
        .clone()
        .filter(|previous| previous.tick.0 < snapshot.tick.0);
    let frame_interpolation = if role == RuntimeRole::Replay {
        net.client_clock.accumulator_ms / AUTHORITY_MS as f32
    } else if let Some(previous) = interpolation_previous.as_deref() {
        let start = crate::ServerTime::from_tick(previous.tick).ms();
        let end = crate::ServerTime::from_tick(snapshot.tick).ms();
        if end <= start {
            0.0
        } else {
            ((body_time_ms - start) as f32 / (end - start) as f32).clamp(0.0, 1.0)
        }
    } else {
        0.0
    };
    let interpolated = interpolation_previous.as_deref().and_then(|previous| {
        let previous_local = previous
            .players
            .iter()
            .find(|(id, _)| *id == local)
            .map(|(_, ps)| ps)?;
        let next_local = snapshot_local?;
        let before = previous.meta.for_client(local)?;
        let current = snapshot.meta.for_client(local)?;
        let linked = before.controls.linked && current.controls.linked;
        (previous_local.is_live_frame()
            && next_local.is_live_frame()
            && before.life_sequence == current.life_sequence
            && (role == RuntimeRole::Replay || linked))
            .then(|| {
                interpolate_player_state(
                    previous_local,
                    next_local,
                    frame_interpolation,
                    net.client_level.content.atlas().is_some(),
                )
            })
    });
    let interpolated = interpolated.map(|pose| {
        let next = snapshot_local.expect("interpolation needs a decoded player");
        if snapshot
            .meta
            .for_client(local)
            .is_some_and(|meta| meta.controls.linked)
        {
            return pose;
        }
        let scene = net.client_collision.0.player_collision();
        keep_interpolated_player_clear(pose, next, |pose| {
            let backend = scene.backend(&[], local.0 as u16, pose.origin);
            let mut stance = *pose;
            let height = movement_iw4::sync_stance_tail(&mut stance);
            let hit = movement_iw4::CollisionBackend::trace(
                &backend,
                movement_iw4::GroundTraceInput {
                    start: pose.origin,
                    end: pose.origin,
                    mins: [-15.0, -15.0, 0.0],
                    maxs: [15.0, 15.0, height],
                    tracemask: sim::MASK_PLAYER_SOLID,
                },
            );
            hit.startsolid == 0 && hit.allsolid == 0
        })
    });
    net.present_local_census = PresentLocalCensus {
        choice: Some(if interpolated.is_some() {
            "interpolated"
        } else if armed {
            PresentedSnapshot::presentation_local_choice(
                snapshot_local,
                predicted_ps.as_ref(),
                previous.as_ref(),
            )
        } else {
            PresentedSnapshot::presentation_local_choice_unarmed(snapshot_local)
        }),
        snapshot_delta_time: snapshot_local.map(|ps| ps.delta_time),
        predicted_delta_time: predicted_ps.as_ref().map(|ps| ps.delta_time),
    };
    let mut predicted = match interpolated {
        Some(interpolated) if role != RuntimeRole::Replay => {
            let next = snapshot_local.expect("interpolation needs a decoded player");
            let predicted = if armed {
                PresentedSnapshot::presentation_local_player_state(
                    snapshot_local,
                    predicted_ps,
                    previous,
                )
            } else {
                *next
            };
            crate::client::presentation::presented::linked_player_pose(
                predicted,
                next,
                &interpolated,
            )
        }
        Some(interpolated) => interpolated,
        None if armed => PresentedSnapshot::presentation_local_player_state(
            snapshot_local,
            predicted_ps,
            previous,
        ),
        None => PresentedSnapshot::presentation_local_player_state_unarmed(snapshot_local),
    };
    let render_time_ms = if role == RuntimeRole::Replay {
        (snapshot.tick.0 as i32 + 1) * AUTHORITY_MS + net.client_clock.accumulator_ms as i32
    } else {
        net.frame_clock.time()
    };

    let mut remote_poses = HashMap::new();
    let mut remote_provenance = HashMap::new();
    for (id, _) in &snapshot.players {
        if *id == local && !archived {
            continue;
        }
        match net.remote_proxy.0.interpolate_at(*id, render_time_ms) {
            ProxySample::Pose { ps, provenance } => {
                remote_poses.insert(*id, ps);
                remote_provenance.insert(*id, provenance);
            }
            ProxySample::Starved { held, provenance } => {
                if let Some(held_ps) = held {
                    remote_poses.insert(*id, held_ps);
                }
                remote_provenance.insert(*id, provenance);
            }
        }
    }

    if archived && let Some(seat) = remote_poses.remove(&local) {
        predicted = seat;
    }
    for entry in net.centity_slots.iter_entries_mut() {
        let runtime = &mut entry.runtime;
        runtime.presented_player = None;
        if runtime.pose_e_type as i32 == entity_iw4::ET_PLAYER
            && let Ok(number) = u32::try_from(runtime.next_state.client_num)
            && let Some(ps) = remote_poses.get(&sim::ClientId(number))
        {
            runtime.origin = ps.origin;
            runtime.angles = ps.viewangles;
            let provenance = remote_provenance[&sim::ClientId(number)];
            let sample_time = match provenance.outcome {
                crate::PresentationSampleOutcome::Exact { snapshot }
                | crate::PresentationSampleOutcome::Starved {
                    held_snapshot: Some(snapshot),
                    ..
                } => snapshot.0 as i32 * AUTHORITY_MS,
                crate::PresentationSampleOutcome::Interpolated { .. } => {
                    provenance.effective_time.0
                }
                crate::PresentationSampleOutcome::Starved {
                    held_snapshot: None,
                    ..
                } => unreachable!("a timeline.proxy pose always has a source snapshot"),
            };
            runtime.presented_player = Some((
                crate::player_state_to_entity_state(sim::ClientId(number), ps),
                sample_time,
            ));
        } else {
            runtime.present_pose(body_time_ms);
        }
    }

    let view_offset = if archived {
        [0.0; 3]
    } else {
        net.client_prediction
            .0
            .predicted_error()
            .offset_for_pm_type(predicted.pm_type)
    };
    net.presented
        .publish_proxied(snap_arc, local, predicted, remote_poses, remote_provenance);
    net.presented.set_view_offset(view_offset);
    net.presented.set_snapshot_interpolation(
        interpolation_previous,
        frame_interpolation,
        body_time_ms,
    );
    net.presented.set_trajectory_sample(
        archived.then_some(body_time_ms),
        archived
            .then(|| {
                net.remote_proxy
                    .0
                    .snapshot_after(local, net.frame_clock.time())
            })
            .flatten(),
    );
}

pub(crate) fn replay_client_prediction(net: &mut NetState) {
    if !net.last_adopted.applied_this_frame {
        return;
    }
    let Some(snapshot) = net.last_adopted.next_snap.clone() else {
        return;
    };
    let mut scene = build_prediction_scene(
        &net.client_level,
        &net.client_collision,
        &mut net.centity_slots,
        Some(snapshot.as_ref()),
    );
    net.client_prediction.get_mut().0.on_authority(
        snapshot.as_ref(),
        net.last_adopted.prediction_ack,
        &mut scene,
    );
}
