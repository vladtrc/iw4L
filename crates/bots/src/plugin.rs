use async_task::Task;
use frame::{FrameState, RuntimeRole};
use futures_lite::future;
use net::{AUTHORITY_MS, NetState, look_angles_from_degrees};
use sim::{ClientAction, ClientLifecycle, SimWorld, Tick};

use crate::brain::BrainContext;
use crate::nav::{self, NAV_HULL, NAV_SCHEMA, NavGraph};
use crate::query::{Budgeted, TraceBudget};
use crate::roster::{
    BotAddQueue, BotFireQueue, BotHold, BotRoster, BotTpQueue, BotTpTarget, BotTpWhere,
    default_class_index,
};
use crate::sensor;
use crate::telemetry::ArenaTelemetry;

const VIEW_PITCH_DOWN: f32 = 85.0;
const TRACE_QUOTA: u32 = 96;
const ASTAR_QUOTA: u32 = 2048;

#[derive(Default)]
struct BotNav {
    graph: NavGraph,
    pending: Option<(u64, Task<NavGraph>, Option<asset_transport::StageHandle>)>,
}

#[derive(Default)]
pub struct BotsState {
    pub roster: BotRoster,
    pub add_queue: BotAddQueue,
    pub hold: BotHold,
    pub tp_queue: BotTpQueue,
    pub fire_queue: BotFireQueue,
    pub telemetry: ArenaTelemetry,
    nav: BotNav,
}

impl BotsState {
    pub fn exit_match_scope(&mut self) {
        self.roster = BotRoster::default();
        self.nav = BotNav::default();
        self.telemetry.reset();
    }
}

pub struct BotsPlugin;

impl BotsPlugin {
    pub fn init() -> BotsState {
        BotsState::default()
    }
}

pub fn pre_update_prepare_navigation(
    frame: &mut FrameState,
    net: &NetState,
    bots: &mut BotsState,
    load: Option<&assets::LoadRuntime>,
) {
    if !frame.in_match() {
        return;
    }
    prepare_navigation(frame, net, bots, load);
}

pub fn pre_update_fill_and_add(frame: &FrameState, net: &NetState, bots: &mut BotsState) {
    if !frame.in_match() {
        return;
    }
    fill_bots_from_rules(frame, net, bots);
    drain_bot_add_queue(net, bots);
}

pub fn pre_update_boot_and_tp(frame: &FrameState, net: &mut NetState, bots: &mut BotsState) {
    if !frame.in_match() {
        return;
    }
    evict_bots_claiming_local_client(&mut bots.roster, net.local_present_client.0);
    boot_bots(frame, net, bots);
    apply_bot_tp(net, bots);
}

pub fn fixed_think(frame: &FrameState, net: &mut NetState, bots: &mut BotsState) {
    if !net::authority_should_tick(frame, net) || !frame.in_match() {
        return;
    }
    evict_bots_claiming_local_client(&mut bots.roster, net.local_present_client.0);
    think_bots(net, bots);
}

fn fill_bots_from_rules(frame: &FrameState, net: &NetState, bots: &mut BotsState) {
    if bots.roster.rules_filled || frame.lifecycle.scope != frame::MatchScope::Live {
        return;
    }
    let Some(world) = net.authority_world.as_ref() else {
        return;
    };
    bots.roster.rules_filled = true;
    let Some(rules) = frame.host_match_rules.as_ref() else {
        return;
    };
    let count = |dvar: &str| {
        rules
            .0
            .iter()
            .find(|(name, _)| name == dvar)
            .and_then(|(_, value)| value.trim().parse::<u32>().ok())
            .unwrap_or(0)
    };
    let enemies = count(sim::ENEMY_BOTS_DVAR);
    let friends = if world.0.game_mode_kind() == gamemode_iw4::GameModeKind::FreeForAll {
        0
    } else {
        count(sim::FRIENDLY_BOTS_DVAR)
    };
    bots.add_queue.push_side(enemies, crate::BotSide::Enemy);
    bots.add_queue.push_side(friends, crate::BotSide::Friendly);
    if enemies > 0 || friends > 0 {
        diag::info!(
            Sim,
            "bots: game rules add {enemies} enemy and {friends} friendly"
        );
    }
}

fn drain_bot_add_queue(net: &NetState, bots: &mut BotsState) {
    let requests = bots.add_queue.drain();
    if requests.is_empty() {
        return;
    }
    let mut taken = vec![net.local_present_client.0];
    if let Some(world) = net.authority_world.as_ref() {
        taken.extend(world.0.clients_scoreboard().into_iter().map(|(id, _)| id));
    }
    if let Some(hub) = net.udp_authority_hub.as_ref() {
        taken.extend(hub.connections.clients().map(sim::ClientId));
    }
    for request in requests {
        let count = request.count;
        let added = bots.roster.add_bot_request(&request, &taken);
        if added.len() < count as usize {
            diag::warn!(
                Sim,
                "bots: add {count} — only {} minted, the roster is full",
                added.len()
            );
        }
        diag::info!(
            Sim,
            "bots: add {count} (brain={} dummy={}) → clients {:?}",
            request.brain.as_deref().unwrap_or(crate::DEFAULT_BRAIN),
            request.dummy,
            added.iter().map(|id| id.0).collect::<Vec<_>>()
        );
    }
}

fn evict_bots_claiming_local_client(roster: &mut BotRoster, local: sim::ClientId) {
    if !roster.is_bot(local) {
        return;
    }
    roster.bots.retain(|bot| bot.id != local);
    diag::warn!(
        Sim,
        "bots: retired the slot on client {} — that id is the local player",
        local.0
    );
}

fn boot_bots(frame: &FrameState, net: &mut NetState, bots: &mut BotsState) {
    let Some(world) = net.authority_world.as_mut() else {
        return;
    };
    if frame.lifecycle.scope != frame::MatchScope::Live {
        return;
    }
    let seed = bots.roster.seed;
    let team_based = world.0.game_mode_kind() != gamemode_iw4::GameModeKind::FreeForAll;
    let local_team = match world.0.client_state_team(net.local_present_client.0) {
        Some(entity_iw4::TEAM_AXIS) => Some(("axis", "allies")),
        Some(entity_iw4::TEAM_ALLIES) => Some(("allies", "axis")),
        _ => None,
    };
    for bot in &mut bots.roster.bots {
        if bot.joined {
            continue;
        }
        let team = match bot.side.filter(|_| team_based) {
            None => None,
            Some(side) => {
                let Some((mine, theirs)) = local_team else {
                    continue;
                };
                Some(match side {
                    crate::BotSide::Friendly => mine,
                    crate::BotSide::Enemy => theirs,
                })
            }
        };
        if world.0.gsc_realm() == Some(sim::script::FamilyId::IW4)
            && let Err(error) = world
                .0
                .persistent_data_mut()
                .admit_temporary(bot.id, bot.account)
        {
            diag::warn!(
                Sim,
                "bots: client {} account admission failed: {error:?}",
                bot.id.0
            );
            continue;
        }
        let index = pick_bot_class_index(
            &world.0,
            seed,
            bot.id,
            bot.class_picks,
            bot.fixed_class
                .as_deref()
                .or(bots.roster.locked_class.as_deref()),
        );
        let queued = [
            net.action_inbox.push(bot.id, ClientAction::JoinMatch),
            team.map_or(Ok(()), |team| {
                match (
                    sim::menu_response_field(sim::TEAM_MENU),
                    sim::menu_response_field(team),
                ) {
                    (Some(menu), Some(response)) => net
                        .action_inbox
                        .push(bot.id, ClientAction::MenuResponse { menu, response }),
                    _ => Ok(()),
                }
            }),
            net.action_inbox
                .push(bot.id, ClientAction::ChooseDefaultClass { index }),
            net.action_inbox.push(
                bot.id,
                ClientAction::SetName {
                    name: entity_iw4::pack_client_state_name(&bot.name),
                },
            ),
        ];
        if let Some(error) = queued.into_iter().find_map(Result::err) {
            diag::warn!(Sim, "bots: client {} not booted — {error}", bot.id.0);
            continue;
        }
        bot.joined = true;
        bot.class_picks += 1;
        diag::info!(
            Sim,
            "bots: JoinMatch+changeclass client={} pick={index} requested_side={:?} requested_team={team:?} mode={:?}",
            bot.id.0,
            bot.side,
            world.0.game_mode_kind(),
        );
    }
}

fn apply_bot_tp(net: &mut NetState, bots: &mut BotsState) {
    let requests = bots.tp_queue.drain();
    if requests.is_empty() {
        return;
    }
    let Some(world) = net.authority_world.as_ref() else {
        return;
    };
    let local = net.local_present_client.0;
    let snapshot = world.0.snapshot(Tick(0));
    let local_ps = snapshot
        .meta
        .for_client(local)
        .is_some_and(|m| m.lifecycle == ClientLifecycle::Alive)
        .then(|| {
            snapshot
                .players
                .iter()
                .find(|(id, _)| *id == local)
                .map(|(_, ps)| ps)
        })
        .flatten();
    for request in requests {
        let ids: Vec<sim::ClientId> = match request.target {
            BotTpTarget::All => bots.roster.bots.iter().map(|b| b.id).collect(),
            BotTpTarget::Id(id) => {
                if bots.roster.is_bot(id) {
                    vec![id]
                } else {
                    diag::warn!(Sim, "bots: tp skipped — client {} is not a bot", id.0);
                    Vec::new()
                }
            }
        };
        for id in ids {
            let current = snapshot
                .players
                .iter()
                .find(|(c, _)| *c == id)
                .map(|(_, ps)| ps.viewangles)
                .unwrap_or([0.0, 0.0, 0.0]);
            let (origin, angles) = match request.where_ {
                BotTpWhere::Absolute { origin, yaw, pitch } => {
                    let mut angles = current;
                    if let Some(yaw) = yaw {
                        angles[1] = yaw;
                    }
                    if let Some(pitch) = pitch {
                        angles[0] = pitch;
                    }
                    (origin, angles)
                }
                BotTpWhere::Above { height } => {
                    let Some(ps) = local_ps else {
                        diag::warn!(Sim, "bots: tp above skipped — local not Alive");
                        continue;
                    };
                    let origin = [ps.origin[0], ps.origin[1], ps.origin[2] + height];
                    (origin, aim_viewangles(origin, ps.origin))
                }
            };
            if let Err(error) = net
                .action_inbox
                .push(id, ClientAction::Move { origin, angles })
            {
                diag::warn!(Sim, "bots: tp client={} not queued — {error}", id.0);
                continue;
            }
            diag::info!(
                Sim,
                "bots: tp client={} ({:.1} {:.1} {:.1})",
                id.0,
                origin[0],
                origin[1],
                origin[2]
            );
        }
    }
}

fn think_bots(net: &mut NetState, bots: &mut BotsState) {
    for bot in &bots.roster.bots {
        net.reliable_hub.ack_all(bot.id);
    }
    if bots.roster.bots.is_empty() {
        bots.fire_queue.drain();
        return;
    }
    let Some(world) = net.authority_world.as_mut() else {
        return;
    };

    let snapshot = world
        .0
        .snapshot(Tick(net.authority_clock.tick.saturating_sub(1)));
    let fires = bots.fire_queue.drain();
    let mut budget = TraceBudget::new(TRACE_QUOTA);
    let mut astar = ASTAR_QUOTA;
    let count = bots.roster.bots.len();
    let start = (net.authority_clock.tick as usize / 2) % count.max(1);
    let seed = bots.roster.seed;
    let locked_class = bots.roster.locked_class.clone();
    bots.telemetry.record_minimap(&world.0, &bots.nav.graph);
    let telemetry_active = bots.telemetry.is_active();
    let scoreboard = telemetry_active
        .then(|| world.0.clients_scoreboard())
        .unwrap_or_default();
    for offset in 0..count {
        let bot = &mut bots.roster.bots[(start + offset) % count];
        let score_row = scoreboard
            .iter()
            .find(|(id, _)| *id == bot.id)
            .map(|(_, state)| state);
        let Some(meta) = snapshot.meta.for_client(bot.id) else {
            continue;
        };
        if meta.lifecycle != ClientLifecycle::Alive {
            if let Some(row) = score_row {
                bots.telemetry.record_scoreboard_delta(
                    net.authority_clock.tick,
                    net.authority_clock.time_ms,
                    bot.id,
                    &bot.name,
                    &bot.brain_id,
                    row,
                );
            }
            if let Some(brain) = bot.brain.as_mut() {
                brain.on_inactive();
            }
            continue;
        }
        if bot.class_picked_in != Some(meta.life_sequence) {
            bot.class_picked_in = Some(meta.life_sequence);
            let index = pick_bot_class_index(
                &world.0,
                seed,
                bot.id,
                bot.class_picks,
                bot.fixed_class.as_deref().or(locked_class.as_deref()),
            );
            match net
                .action_inbox
                .push(bot.id, ClientAction::ChooseDefaultClass { index })
            {
                Ok(()) => bot.class_picks += 1,
                Err(error) => diag::warn!(
                    Sim,
                    "bots: client {} class pick not queued — {error}",
                    bot.id.0
                ),
            }
        }
        let frozen = snapshot
            .meta
            .for_client(bot.id)
            .is_some_and(|m| m.controls.frozen);
        let mut cmd = if bots.hold.0 || frozen || bot.brain.is_none() {
            let Some((_, ps)) = snapshot.players.iter().find(|(id, _)| *id == bot.id) else {
                continue;
            };
            playerstate_iw4::UserCmd {
                server_time: net.authority_clock.time_ms,
                angles: look_angles_from_degrees(std::array::from_fn(|axis| {
                    ps.viewangles[axis] - ps.delta_angles[axis]
                })),
                weapon: ps.weapon as u16,
                weapon_mapped: ps.weapon as u16,
                ..playerstate_iw4::UserCmd::default()
            }
        } else if let Some(brain) = bot.brain.as_mut() {
            let traces_before = budget.remaining;
            let astar_before = astar;
            let started = std::time::Instant::now();
            let mut queried = Budgeted::new(&mut world.0, &mut budget);
            let Some(obs) =
                sensor::observe_focused(&snapshot, bot.id, &mut queried, brain.focus_target())
            else {
                continue;
            };
            let mut ctx = BrainContext {
                obs: &obs,
                world: &mut queried,
                nav: Some(&bots.nav.graph),
                astar_budget: &mut astar,
                dt_ms: AUTHORITY_MS,
            };
            let mut cmd = brain.think(&mut ctx);
            cmd.server_time = net.authority_clock.time_ms;
            if telemetry_active {
                let think_us = started.elapsed().as_micros() as u64;
                let traces_used = traces_before.saturating_sub(budget.remaining);
                let astar_used = astar_before.saturating_sub(astar);
                bots.telemetry.record_tick(
                    net.authority_clock.tick,
                    net.authority_clock.time_ms,
                    bot.id,
                    &bot.name,
                    &bot.brain_id,
                    &obs,
                    &cmd,
                    score_row,
                    think_us,
                    traces_used,
                    astar_used,
                    brain.debug_note(),
                );
            }
            cmd
        } else {
            continue;
        };
        if fires.iter().any(|target| match target {
            BotTpTarget::All => true,
            BotTpTarget::Id(id) => *id == bot.id,
        }) {
            cmd.buttons |= playerstate_iw4::buttons::ATTACK;
        }
        net.cmd_inbox.push(bot.id, None, cmd, None);
    }
}

fn prepare_navigation(
    frame: &mut FrameState,
    net: &NetState,
    bots: &mut BotsState,
    load: Option<&assets::LoadRuntime>,
) {
    frame.bot_navigation_ready.0 = frame::WorldReadiness::new(frame::ReadinessState::Pending);
    if !matches!(frame.role, RuntimeRole::Listen | RuntimeRole::Dedicated) {
        frame.bot_navigation_ready.0.state = frame::ReadinessState::Ready;
        return;
    }
    if frame.lifecycle.scope != frame::MatchScope::Live {
        return;
    }
    let Some(world) = net.authority_world.as_ref() else {
        return;
    };
    if refresh_nav(
        &world.0,
        &mut bots.nav,
        load.and_then(|state| state.process.as_ref()),
    ) {
        frame.bot_navigation_ready.0.state = frame::ReadinessState::Ready;
    }
}

fn refresh_nav(world: &SimWorld, nav: &mut BotNav, load: Option<&assets::MapLoadProcess>) -> bool {
    let digest = nav_digest(world);
    if nav.graph.digest == digest && nav.graph.schema == NAV_SCHEMA && nav.graph.hull == NAV_HULL {
        return true;
    }
    if let Some((pending_digest, task, stage)) = nav.pending.as_mut()
        && *pending_digest == digest
    {
        if let Some(graph) = future::block_on(future::poll_once(task)) {
            nav.graph = graph;
            // The bake is only navigation once this graph is the one the bots
            // will read, which is here and not on the worker.
            if let Some(stage) = stage.take() {
                // What the walk actually produced: the links bots route over.
                // Nodes alone say how finely the grid was sampled; edges say
                // how much of the map turned out to be connected.
                let edges: usize = nav.graph.adj.iter().map(Vec::len).sum();
                stage.set_completed(edges as u64);
                stage.done();
            }
            nav.pending = None;
            return true;
        }
        return false;
    }
    // A bake is one indivisible walk of the grid, so nothing counts up while it
    // runs; the edge count is written once, when the graph it produced is the
    // one the bots read.
    let stage = load.map(|load| {
        load.progress
            .begin(asset_transport::StageId::Navigation, None)
    });
    let mut seeds = world.authored_spawn_origins();
    seeds.extend(
        world
            .objectives
            .compass
            .iter()
            .map(|objective| objective.origin),
    );
    let content = world.content();
    let atlas = content.atlas().cloned();
    if let Some(atlas) = &atlas {
        seeds.extend(
            atlas
                .portals
                .iter()
                .flat_map(|pair| [pair.a, pair.b])
                .filter(|door| door.world == sim::world_graph::WorldId::ROOT)
                .map(nav::portal_entrance),
        );
    }
    let bounds = nav::playable_bounds(world.clip_brushes(), &seeds);
    let collision = world.collision_scene();
    let generation = nav.graph.generation.wrapping_add(1);
    nav.pending = Some((
        digest,
        assets::spawn_load(async move {
            let mut graph = navigation_for(&collision, bounds, &seeds, digest);
            if let Some(atlas) = &atlas {
                for (world_id, world) in atlas.worlds.iter().enumerate().skip(1) {
                    let offset = sim::world_graph::world_offset(world_id);
                    let door_seeds: Vec<_> = atlas
                        .portals
                        .iter()
                        .flat_map(|pair| [pair.a, pair.b])
                        .filter(|door| door.world.index() == world_id)
                        .map(nav::portal_entrance)
                        .collect();
                    let native: Vec<_> = door_seeds
                        .iter()
                        .map(|p| std::array::from_fn(|i| p[i] - offset[i]))
                        .collect();
                    let bounds = nav::playable_bounds(&world.brushes, &native).map(|(lo, hi)| {
                        (
                            std::array::from_fn(|i| lo[i] + offset[i]),
                            std::array::from_fn(|i| hi[i] + offset[i]),
                        )
                    });
                    let world_digest =
                        assets::fnv1a64_more(digest, &(world_id as u64).to_le_bytes());
                    let extra = navigation_for(&collision, bounds, &door_seeds, world_digest);
                    if !nav::append_world(&mut graph, extra) {
                        break;
                    }
                }
                nav::link_portals(&collision, &mut graph, atlas);
                diag::info!(
                    Sim,
                    "bots: atlas navigation: {} nodes, {} portal edges",
                    graph.nodes.len(),
                    graph
                        .adj
                        .iter()
                        .flatten()
                        .filter(|edge| edge.kind == nav::TraversalKind::Portal)
                        .count()
                );
            }
            graph.generation = generation;
            graph
        }),
        stage,
    ));
    false
}

const NAV_CACHE_KIND: &str = "nav";

fn nav_digest(world: &SimWorld) -> u64 {
    let parts = world.content_components();
    let mut digest = assets::fnv1a64_more(
        assets::fnv1a64(&parts.map.to_le_bytes()),
        &parts.models.to_le_bytes(),
    );
    if let Some(atlas) = world.content().atlas() {
        for world in &atlas.worlds {
            digest = assets::fnv1a64_more(digest, world.zone.as_bytes());
        }
        for pair in &atlas.portals {
            for door in [pair.a, pair.b] {
                digest = assets::fnv1a64_more(digest, &(door.world.index() as u64).to_le_bytes());
                for value in door
                    .base
                    .into_iter()
                    .chain(door.normal)
                    .chain([door.width, door.height])
                {
                    digest = assets::fnv1a64_more(digest, &value.to_le_bytes());
                }
            }
            digest = assets::fnv1a64_more(digest, &[u8::from(pair.flip)]);
        }
    }
    digest
}

/// The digest, schema and hull that decide in-memory reuse are the whole key,
/// so the same map read back from disk is the same graph the walk would bake.
fn nav_cache_key(digest: u64) -> String {
    format!("{digest:016x}-{NAV_SCHEMA}-{NAV_HULL:08x}")
}

/// Walking the grid costs seconds of load, and a match teardown drops the graph
/// with the roster, so the second start of a map would pay it again. Keep the
/// bake in the artifact cache under its own key and only walk on a miss.
fn navigation_for(
    collision: &sim::CollisionScene,
    bounds: Option<([f32; 3], [f32; 3])>,
    seeds: &[[f32; 3]],
    digest: u64,
) -> NavGraph {
    let key = nav_cache_key(digest);
    if let Some(graph) = asset_transport::cooked_bundle::MappedCache::open(NAV_CACHE_KIND, &key)
        .as_deref()
        .and_then(NavGraph::cache_decode)
        && graph.digest == digest
        && graph.schema == NAV_SCHEMA
        && graph.hull == NAV_HULL
    {
        diag::info!(
            Sim,
            "bots: navigation read from cache: {} nodes, {} drops{}",
            graph.nodes.len(),
            graph.drops,
            if graph.truncated { ", truncated" } else { "" }
        );
        return graph;
    }
    let started = std::time::Instant::now();
    let mut graph = NavGraph::default();
    bake_navigation(collision, bounds, seeds, digest, &mut graph);
    diag::info!(
        Sim,
        "bots: navigation prepared in {:.1}ms on worker",
        started.elapsed().as_secs_f64() * 1000.0
    );
    if let Err(error) = assets::cache_put(NAV_CACHE_KIND, &key, &graph.cache_encode()) {
        diag::warn!(Sim, "bots: navigation cache store {key}: {error}");
    }
    graph
}

fn bake_navigation(
    collision: &sim::CollisionScene,
    bounds: Option<([f32; 3], [f32; 3])>,
    seeds: &[[f32; 3]],
    digest: u64,
    graph: &mut NavGraph,
) {
    if graph.digest == digest && graph.schema == NAV_SCHEMA && graph.hull == NAV_HULL {
        return;
    }
    let generation = graph.generation.wrapping_add(1);
    let Some(bounds) = bounds else {
        *graph = NavGraph {
            generation,
            digest,
            schema: NAV_SCHEMA,
            hull: NAV_HULL,
            ..NavGraph::default()
        };
        return;
    };
    *graph = nav::bake_seeded(collision, bounds, digest, seeds);
    graph.generation = generation;
}

fn pick_bot_class_index(
    world: &SimWorld,
    seed: u64,
    client: sim::ClientId,
    pick: u32,
    preset_name: Option<&str>,
) -> u8 {
    if let Some(name) = preset_name {
        if let Some(showcase_idx) = frame::showcase_classes()
            .iter()
            .position(|preset| preset.name.eq_ignore_ascii_case(name))
            && let Some(index) = world.bot_class_index_for_id(sim::ClassId(showcase_idx as u32))
        {
            return index;
        }
        diag::warn!(
            Sim,
            "bots: class preset `{name}` not found or locked; falling back to random default class"
        );
    }
    default_class_index(seed, client, pick)
}

fn aim_viewangles(from: [f32; 3], target: [f32; 3]) -> [f32; 3] {
    let dir = [
        target[0] - from[0],
        target[1] - from[1],
        target[2] - from[2],
    ];
    if dir[0] == 0.0 && dir[1] == 0.0 {
        let pitch = if dir[2] < 0.0 {
            VIEW_PITCH_DOWN
        } else {
            -VIEW_PITCH_DOWN
        };
        return [pitch, 0.0, 0.0];
    }
    let mut angles = math_iw4::vect_to_angles(dir);
    angles[0] = math_iw4::angle_normalize_360(angles[0]);
    angles[1] = math_iw4::angle_normalize_360(angles[1]);
    if angles[0] > 180.0 {
        angles[0] -= 360.0;
    }
    angles[0] = angles[0].clamp(-VIEW_PITCH_DOWN, VIEW_PITCH_DOWN);
    angles
}
