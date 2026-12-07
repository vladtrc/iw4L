//! Osprey — a 1v1 sniper duel brain for `mp_rust`.
//!
//! The duel is decided by who has the other inside the 90° sensor cone first
//! and finishes the 400 ms scope-in with a settled spread: a fully scoped
//! Intervention kills on the first round to the chest. The bot keeps a belief
//! of where the opponent can be over the navigation graph, points its cone at
//! the most probable visible mass, walks toward the mass it cannot see from
//! here, and quickscopes: it scopes only for a shot, never past the arena's
//! three-second limit.
//! Everything it knows about the opponent comes from `BotObservation`, its own
//! deaths and kills, and the budgeted world queries.

mod belief;

use math_iw4::{angle_subtract, angle_vectors, vect_to_angles, yaw_vectors_2d};
use playerstate_iw4::{UserCmd, buttons};
use sim::{ClientId, LifeSequence};

use crate::brain::{BotBrain, BrainContext, encode_viewangles};
use crate::nav::{self, NavGraph, RouteStep, RouteWork, TraversalKind};
use crate::observation::{BotObservation, WeaponAction, WeaponClass};
use crate::query::{ObstacleKind, SightSample, WalkSample, WorldQuery};
use belief::{Belief, Cells, Vis, dist_xy, dist3};

const TICK_S: f32 = 0.05;
/// Aim heights above the feet. The upper torso, neck and head take 1.5x and
/// kill in one round; legs and arms do not.
const AIM_HEIGHTS: [f32; 5] = [50.0, 42.0, 58.0, 34.0, 64.0];
const WAYPOINT_IN: f32 = 20.0;
/// Hip spread at the top of the aim-spread scale, standing.
const SPREAD_MAX_DEG: f32 = 15.0;
/// `aim_spread_scale` decay per tick while scoped: rate 5.0 over 50 ms.
const SPREAD_DECAY: f32 = 0.25;
const RUN_SPEED: f32 = 190.0;
/// Visibility rays per tick spent filling the cell table.
const PROBE_RAYS: u32 = 24;
const LOOK_BINS: usize = 36;
const LOOK_WINDOW: usize = 8;
/// Without a contact a chosen heading is kept this long and approached at a
/// bounded rate: sweeping must not read as a spinning or flickering camera.
const LOOK_DWELL_TICKS: u32 = 10;
const LOOK_TURN_DEG: f32 = 36.0;
/// Arena rule: no more than 3 s (60 ticks) scoped in a row. Scope only for a
/// shot, leave a margin, and rest unscoped before the next scope-in.
const ADS_MAX_TICKS: u32 = 54;
const ADS_REST_TICKS: u32 = 12;
/// Start scoping in while the bolt finishes, so the scope arrives with it.
const SCOPE_LEAD_MS: i32 = 400;
/// A held angle gets a short scoped line check, then a long unscoped gap.
const PEEK_TICKS: u32 = 20;
const PEEK_GAP_TICKS: u32 = 60;

#[derive(Clone, Copy, Debug)]
pub struct Params {
    /// Ticks of target motion to lead; negative follows the command order.
    pub lead_ticks: f32,
    /// Ticks of the bot's own motion the shot origin moves before it fires.
    pub self_lead: f32,
    /// Share of the belief the current view must cover to stop and hold.
    pub hold_frac: f32,
    /// Visible belief mass that earns a short scoped line check.
    pub peek_frac: f32,
    pub fight_strafe: bool,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            lead_ticks: -1.0,
            self_lead: 1.0,
            hold_frac: 0.55,
            peek_frac: 0.3,
            fight_strafe: false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Track {
    id: ClientId,
    pos: [f32; 3],
    vel: [f32; 3],
    seen_tick: u32,
}

#[derive(Debug)]
struct MapModel {
    cells: Cells,
    belief: Belief,
}

#[derive(Debug)]
pub struct Osprey {
    params: Params,
    kind: &'static str,
    seed: u64,
    life: Option<LifeSequence>,
    track: Option<Track>,
    prev_attack: bool,
    ads_streak: u32,
    ads_rest_until: u32,
    peek_from: u32,
    prev_move: bool,
    damage_event: u32,
    map: Option<MapModel>,
    path: Vec<RouteStep>,
    route_goal: Option<[f32; 3]>,
    route_work: RouteWork,
    goal: Option<(u16, u32)>,
    bad_goals: Vec<(u16, u32)>,
    look: Option<f32>,
    look_since: u32,
    spread: f32,
    no_shot_since: Option<u32>,
    progress: ([f32; 3], u32),
    escape: Option<[f32; 3]>,
    last_origin: [f32; 3],
    kill_check: Option<(u32, ClientId, [f32; 3])>,
    reload_after_kill: bool,
    note: &'static str,
}

impl Osprey {
    pub fn new(seed: u64) -> Self {
        Self::with_params(seed, "osprey", Params::default())
    }

    pub fn with_params(seed: u64, kind: &'static str, params: Params) -> Self {
        Self {
            params,
            kind,
            seed,
            life: None,
            track: None,
            prev_attack: false,
            ads_streak: 0,
            ads_rest_until: 0,
            peek_from: 0,
            prev_move: false,
            damage_event: 0,
            map: None,
            path: Vec::new(),
            route_goal: None,
            route_work: RouteWork::default(),
            goal: None,
            bad_goals: Vec::new(),
            look: None,
            look_since: 0,
            spread: 1.0,
            no_shot_since: None,
            progress: ([0.0; 3], 0),
            escape: None,
            last_origin: [0.0; 3],
            kill_check: None,
            reload_after_kill: false,
            note: "spawn",
        }
    }

    fn reset_life(&mut self, obs: &BotObservation) {
        let died = self.life.is_some();
        self.life = Some(obs.self_state.life_sequence);
        self.track = None;
        self.prev_attack = false;
        self.ads_streak = 0;
        self.prev_move = false;
        self.damage_event = obs.self_state.damage_event;
        self.path.clear();
        self.route_goal = None;
        self.route_work.cancel();
        self.goal = None;
        self.look = None;
        self.spread = 1.0;
        self.no_shot_since = None;
        self.kill_check = None;
        self.reload_after_kill = false;
        self.escape = None;
        self.progress = (obs.self_state.origin, obs.tick);
        if died && let Some(m) = &mut self.map {
            let death = Some(self.last_origin);
            m.belief
                .after_own_death(&m.cells, obs.self_state.origin, death);
        }
    }

    fn update_track(&mut self, obs: &BotObservation) {
        let Some(contact) = obs.seen.first() else {
            return;
        };
        let pos = contact.origin;
        let vel = match self.track {
            Some(t) if t.id == contact.id && obs.tick.saturating_sub(t.seen_tick) <= 3 => {
                let dt = (obs.tick - t.seen_tick).max(1) as f32 * TICK_S;
                let mut v = [0.0; 3];
                for i in 0..3 {
                    let raw = (pos[i] - t.pos[i]) / dt;
                    v[i] = (t.vel[i] * 0.4 + raw * 0.6).clamp(-320.0, 320.0);
                }
                v
            }
            _ => [0.0; 3],
        };
        self.track = Some(Track {
            id: contact.id,
            pos,
            vel,
            seen_tick: obs.tick,
        });
    }

    /// Mirror of the simulator's `aim_spread_scale` for this bot: it only
    /// settles while fully scoped, and running or flying during the scope-in
    /// pushes it back up.
    fn update_spread(&mut self, obs: &BotObservation) {
        let me = &obs.self_state;
        let speed = (me.velocity[0].powi(2) + me.velocity[1].powi(2)).sqrt();
        let decay = if me.on_ground {
            SPREAD_DECAY
        } else {
            SPREAD_DECAY * 0.5
        };
        if me.ads_fraction >= 1.0 {
            self.spread -= decay;
        } else {
            let mut inc = 0.0;
            if self.prev_move && speed > 11.0 {
                inc += SPREAD_DECAY * speed / RUN_SPEED;
            }
            if !me.on_ground {
                inc += 1.28 * 2.0 * TICK_S;
            }
            if inc > 0.0 {
                self.spread += inc;
            } else {
                self.spread -= decay;
            }
        }
        self.spread = self.spread.clamp(0.0, 1.0);
    }

    fn update_belief(&mut self, obs: &BotObservation, world: &mut dyn WorldQuery) {
        let Some(m) = &mut self.map else {
            return;
        };
        let me = &obs.self_state;
        let eye = obs.eye();
        let me_cell = m.cells.cell_of(me.origin);
        if let Some(contact) = obs.seen.first() {
            if let Some(c) = m.cells.cell_of(contact.physical_origin) {
                m.belief.collapse(c);
            }
            if self
                .kill_check
                .is_some_and(|(t, id, _)| id == contact.id && obs.tick > t + 1)
            {
                self.kill_check = None;
            }
        } else if let Some((t, id, at)) = self.kill_check {
            let age = obs.tick.saturating_sub(t);
            if age >= 2 && !obs.unsensed.contains(&id) {
                m.belief.respawn_from(&m.cells, at, me_cell);
                self.kill_check = None;
                self.track = None;
                self.reload_after_kill = true;
            } else if age > 8 {
                self.kill_check = None;
            }
        }
        if me.damage_event != self.damage_event {
            self.damage_event = me.damage_event;
            if me.damage_yaw != 255
                && obs.seen.is_empty()
                && let Some(mc) = me_cell
            {
                // The recorded direction is the bullet's travel; the shooter
                // stands the other way.
                let yaw = me.damage_yaw as f32 * 360.0 / 256.0 + 180.0;
                m.belief.shot_from(&m.cells, mc, eye, yaw);
            }
        }
        if obs.tick.is_multiple_of(4) {
            m.belief.diffuse(&m.cells, 0.35);
        }
        if let Some(mc) = me_cell {
            let (forward, _, _) = angle_vectors(me.viewangles);
            if obs.seen.is_empty() {
                m.belief.clear_view(&m.cells, mc, eye, forward);
            }
            m.belief.probe(&m.cells, world, mc, eye, me.id, PROBE_RAYS);
        }
    }

    /// The view direction that covers the most opponent mass, counting mass
    /// that can step into a visible cell from a hidden neighbour.
    fn choose_look(&self, obs: &BotObservation) -> Option<(f32, f32, f32)> {
        let m = self.map.as_ref()?;
        let eye = obs.eye();
        let me_cell = m.cells.cell_of(obs.self_state.origin)?;
        let b = &m.belief;
        let mut bins = [0.0f32; LOOK_BINS];
        let mut pitch = [0.0f32; LOOK_BINS];
        for n in 0..m.cells.len() {
            let v = b.vis(me_cell, n as u16);
            if v == Vis::Hidden {
                continue;
            }
            let mut s = b.p[n];
            for c in &m.cells.nbrs[n] {
                if b.vis(me_cell, *c) == Vis::Hidden {
                    s += 0.5 * b.p[*c as usize] / m.cells.nbrs[*c as usize].len().max(1) as f32;
                }
            }
            if v == Vis::Unknown {
                s *= 0.4;
            }
            if s <= 1e-6 {
                continue;
            }
            let t = m.cells.probe_point(n as u16);
            if dist_xy(t, eye) < 48.0 {
                continue;
            }
            let ang = look_angles(eye, t);
            let bin = (((ang[1] + 180.0) / 10.0).floor() as i32).rem_euclid(LOOK_BINS as i32);
            bins[bin as usize] += s;
            pitch[bin as usize] += s * ang[0];
        }
        let window = |start: usize| -> (f32, f32) {
            let mut sum = 0.0;
            let mut p = 0.0;
            for k in 0..LOOK_WINDOW {
                let i = (start + k) % LOOK_BINS;
                sum += bins[i];
                p += pitch[i];
            }
            (sum, p)
        };
        let center = |start: usize| start as f32 * 10.0 - 180.0 + LOOK_WINDOW as f32 * 5.0;
        let mut best = (0usize, -1.0f32, 0.0f32);
        for start in 0..LOOK_BINS {
            let (sum, p) = window(start);
            if sum > best.1 {
                best = (start, sum, p);
            }
        }
        if best.1 <= 0.0 {
            return None;
        }
        let mut yaw = center(best.0);
        // Keep the current heading unless the new one is clearly better.
        if let Some(cur) = self.look {
            let start = (((angle_subtract(cur, 0.0) + 180.0 - LOOK_WINDOW as f32 * 5.0) / 10.0)
                .round() as i32)
                .rem_euclid(LOOK_BINS as i32) as usize;
            let (sum, _) = window(start);
            if sum >= best.1 * 0.85 {
                yaw = cur;
            }
        }
        let pitch = (best.2 / best.1).clamp(-45.0, 45.0);
        Some((yaw, pitch, best.1))
    }

    /// Seeded 0.9..1.1 factor, so seeds play out different matches.
    fn jitter(&self, cell: u16, epoch: u32) -> f32 {
        let mut x = self.seed ^ (u64::from(cell) << 32) ^ u64::from(epoch);
        x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        x ^= x >> 31;
        0.9 + 0.2 * (x >> 40) as f32 / (1u64 << 24) as f32
    }

    fn pick_goal(&mut self, obs: &BotObservation) -> Option<u16> {
        let m = self.map.as_ref()?;
        let here = obs.self_state.origin;
        let tick = obs.tick;
        self.bad_goals.retain(|(_, until)| *until > tick);
        let me_cell = m.cells.cell_of(here);
        let mut best: Option<(u16, f32)> = None;
        for c in 0..m.cells.len() {
            let cid = c as u16;
            if self.bad_goals.iter().any(|(g, _)| *g == cid) || Some(cid) == me_cell {
                continue;
            }
            let mut s = m.belief.p[c];
            for n in &m.cells.nbrs[c] {
                s += 0.5 * m.belief.p[*n as usize];
            }
            let d = dist3(m.cells.pos[c], here);
            if d < 96.0 {
                continue;
            }
            let score = s / (1.0 + d / 900.0) * self.jitter(cid, tick / 30);
            if best.is_none_or(|(_, bs)| score > bs) {
                best = Some((cid, score));
            }
        }
        best.map(|(c, _)| c)
    }

    fn hunt_move(
        &mut self,
        obs: &BotObservation,
        ctx_world: &mut dyn WorldQuery,
        nav: Option<&NavGraph>,
        astar: &mut u32,
    ) -> Option<[f32; 3]> {
        let graph = nav.filter(|g| !g.is_empty())?;
        let here = obs.self_state.origin;
        let tick = obs.tick;
        let need_new = match self.goal {
            None => true,
            Some((g, since)) => {
                let pos = self.map.as_ref()?.cells.pos[g as usize];
                dist_xy(here, pos) < 72.0 || tick.saturating_sub(since) > 30
            }
        };
        if need_new {
            let prev = self.goal.map(|(g, _)| g);
            let next = self.pick_goal(obs);
            if next != prev {
                self.path.clear();
            }
            self.goal = next.map(|g| (g, tick));
        }
        let (g, _) = self.goal?;
        let goal = self.map.as_ref()?.cells.pos[g as usize];
        match self.follow(here, goal, ctx_world, graph, astar) {
            Ok(step) => step,
            Err(()) => {
                self.bad_goals.push((g, tick + 400));
                self.goal = None;
                None
            }
        }
    }

    fn follow(
        &mut self,
        here: [f32; 3],
        goal: [f32; 3],
        mut world: &mut dyn WorldQuery,
        graph: &NavGraph,
        astar: &mut u32,
    ) -> Result<Option<[f32; 3]>, ()> {
        if self.path.is_empty() || self.route_goal != Some(goal) {
            match nav::find_route_resumable(
                &mut world,
                graph,
                here,
                goal,
                None,
                astar,
                &mut self.route_work,
            ) {
                Ok(path) => {
                    self.path = path;
                    self.route_goal = Some(goal);
                }
                Err(nav::PathError::BudgetExhausted { .. }) => return Ok(None),
                Err(_) => return Err(()),
            }
        }
        while let Some(step) = self.path.first() {
            let close = dist_xy(here, step.position) <= WAYPOINT_IN
                && (here[2] - step.position[2]).abs() < 40.0;
            let skip = self.path.len() > 1
                && self.path[1].kind == TraversalKind::Walk
                && dist_xy(here, step.position) <= 64.0
                && world.walk_hull(here, self.path[1].position) == Ok(WalkSample::Clear);
            if close || skip {
                self.path.remove(0);
            } else {
                break;
            }
        }
        Ok(self.path.first().map(|s| s.position))
    }

    /// Nearest open-map cell a bot stranded in a pocket the bake left
    /// disconnected can walk to in a straight line.
    fn escape_target(
        &mut self,
        here: [f32; 3],
        world: &mut dyn WorldQuery,
        nav: Option<&NavGraph>,
    ) -> Option<[f32; 3]> {
        let m = self.map.as_ref()?;
        let graph = nav?;
        let node = nav::nearest_within(graph, here, 96.0)?;
        if !m
            .cells
            .stranded_comps
            .contains(&graph.component[node as usize])
        {
            self.escape = None;
            return None;
        }
        if let Some(goal) = self.escape {
            return Some(goal);
        }
        let mut open: Vec<[f32; 3]> = (0..m.cells.len())
            .filter(|c| !m.cells.stranded[*c])
            .map(|c| m.cells.pos[c])
            .collect();
        open.sort_by(|a, b| dist3(*a, here).total_cmp(&dist3(*b, here)));
        for goal in open.into_iter().take(32) {
            let lift = |p: [f32; 3]| [p[0], p[1], p[2] + 18.0];
            match world.hull_trace(lift(here), lift(goal)) {
                Ok(t) if !t.startsolid && t.fraction >= 0.99 => {
                    self.escape = Some(goal);
                    return Some(goal);
                }
                Ok(_) => {}
                Err(_) => return None,
            }
        }
        None
    }
}

impl BotBrain for Osprey {
    fn kind(&self) -> &'static str {
        self.kind
    }

    fn focus_target(&self) -> Option<ClientId> {
        self.track.map(|t| t.id)
    }

    fn on_inactive(&mut self) {
        self.path.clear();
        self.route_work.cancel();
        self.prev_attack = false;
    }

    fn debug_note(&self) -> Option<&str> {
        Some(self.note)
    }

    fn think(&mut self, ctx: &mut BrainContext<'_>) -> UserCmd {
        let obs = ctx.obs;
        if self.map.is_none()
            && let Some(graph) = ctx.nav.filter(|g| !g.is_empty())
        {
            let cells = Cells::build(graph);
            let belief = Belief::new(&cells);
            self.map = Some(MapModel { cells, belief });
        }
        if self.life != Some(obs.self_state.life_sequence) {
            self.reset_life(obs);
        }
        self.update_spread(obs);
        self.update_track(obs);
        self.update_belief(obs, ctx.world);
        let me = obs.self_state;
        self.last_origin = me.origin;
        let eye = obs.eye();
        let primary = obs
            .inventory
            .iter()
            .find(|s| s.class == WeaponClass::Sniper && s.facts.selectable)
            .copied();
        let mut cmd = UserCmd {
            weapon: me.weapon,
            weapon_mapped: me.weapon,
            ..UserCmd::default()
        };
        let mut look: Option<[f32; 2]> = None;
        let mut move_to: Option<[f32; 3]> = None;
        let mut want_ads = false;
        let mut attack = false;
        let mut jump = false;

        if let Some(p) = primary
            && me.weapon != p.weapon
            && me.weapon_action.is_settled()
        {
            cmd.weapon = p.weapon;
            cmd.weapon_mapped = p.weapon;
        }

        let visible = obs.seen.first().copied();
        if let Some(contact) = visible {
            let k = self.params.self_lead * TICK_S;
            let eye = [
                eye[0] + me.velocity[0] * k,
                eye[1] + me.velocity[1] * k,
                eye[2] + me.velocity[2] * k,
            ];
            let track = self.track.expect("track updated from a visible contact");
            // Commands run in client order and each shot is traced right after
            // its own move: a lower id fires before the target moves this tick.
            let lead_ticks = if self.params.lead_ticks >= 0.0 {
                self.params.lead_ticks
            } else if me.id.0 < contact.id.0 {
                0.0
            } else {
                1.0
            };
            let lead = lead_ticks * TICK_S;
            let predicted = [
                contact.origin[0] + track.vel[0] * lead,
                contact.origin[1] + track.vel[1] * lead,
                contact.origin[2] + track.vel[2] * lead,
            ];
            let mut aim: Option<[f32; 3]> = None;
            let mut fallback: Option<[f32; 3]> = None;
            let mut blocked_by = "none";
            for h in AIM_HEIGHTS {
                let point = [predicted[0], predicted[1], predicted[2] + h];
                let dir = normalize([point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]]);
                let past = [
                    point[0] + dir[0] * 24.0,
                    point[1] + dir[1] * 24.0,
                    point[2] + dir[2] * 24.0,
                ];
                match ctx.world.shot_ray(eye, past, me.id) {
                    Ok(SightSample::HitPlayer { client, .. }) if client == contact.id => {
                        aim = Some(point);
                        break;
                    }
                    Ok(SightSample::Clear) => {
                        fallback.get_or_insert(point);
                    }
                    Ok(SightSample::Blocked {
                        obstacle: ObstacleKind::Glass,
                        ..
                    }) => {
                        fallback.get_or_insert(point);
                        blocked_by = "glass";
                    }
                    Ok(SightSample::Blocked { obstacle, fraction }) => {
                        if blocked_by == "none" {
                            blocked_by = match obstacle {
                                ObstacleKind::World if fraction > 0.9 => "world_near_target",
                                ObstacleKind::World => "world",
                                ObstacleKind::StaticOrLinked => "static",
                                _ => "other",
                            };
                        }
                    }
                    Ok(SightSample::HitPlayer { .. }) => blocked_by = "player",
                    Ok(SightSample::Unknown) => blocked_by = "unknown",
                    Err(_) => {
                        blocked_by = "denied";
                        break;
                    }
                }
            }
            let shot = aim.or(fallback);
            if shot.is_some() {
                self.no_shot_since = None;
            } else if self.no_shot_since.is_none() {
                self.no_shot_since = Some(obs.tick);
            }
            let point = shot.unwrap_or([predicted[0], predicted[1], predicted[2] + 50.0]);
            look = Some(look_angles(eye, point));
            let dist = dist3(eye, point).max(1.0);
            let tolerance = (7.0 / dist).atan().to_degrees();
            let settled = me.ads_fraction >= 1.0 && SPREAD_MAX_DEG * self.spread <= tolerance;
            let ready = me.weapon == primary.map_or(0, |p| p.weapon)
                && me.weapon_action == WeaponAction::Ready
                && me.weapon_time_ms <= 0
                && me.ammo_clip > 0;
            want_ads = me.weapon_time_ms <= SCOPE_LEAD_MS;
            if shot.is_some() && ready && settled && !self.prev_attack {
                attack = true;
                if aim.is_some() {
                    self.kill_check = Some((obs.tick, contact.id, me.origin));
                }
            }
            self.note = if attack {
                "fight:fire"
            } else if shot.is_some() && !settled {
                "fight:settle"
            } else if shot.is_some() {
                "fight:cycle"
            } else {
                match blocked_by {
                    "world_near_target" => "fight:cover_near",
                    "world" => "fight:cover",
                    "static" => "fight:static",
                    "denied" => "fight:denied",
                    "player" => "fight:player",
                    _ => "fight:blocked",
                }
            };
            if let Some(since) = self.no_shot_since
                && obs.tick.saturating_sub(since) > 6
            {
                let to = [
                    contact.origin[0] - me.origin[0],
                    contact.origin[1] - me.origin[1],
                ];
                let len = (to[0] * to[0] + to[1] * to[1]).sqrt().max(1.0);
                let side = if (obs.tick / 40).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                move_to = Some([
                    me.origin[0] - to[1] / len * side * 64.0,
                    me.origin[1] + to[0] / len * side * 64.0,
                    me.origin[2],
                ]);
            } else if self.params.fight_strafe && me.ads_fraction >= 1.0 {
                let to = [
                    contact.origin[0] - me.origin[0],
                    contact.origin[1] - me.origin[1],
                ];
                let len = (to[0] * to[0] + to[1] * to[1]).sqrt().max(1.0);
                let side = if (obs.tick / 12).is_multiple_of(2) {
                    1.0
                } else {
                    -1.0
                };
                move_to = Some([
                    me.origin[0] - to[1] / len * side * 64.0,
                    me.origin[1] + to[0] / len * side * 64.0,
                    me.origin[2],
                ]);
            }
        } else {
            self.no_shot_since = None;
            let recent = self
                .track
                .filter(|t| obs.tick.saturating_sub(t.seen_tick) <= 10);
            if let Some(t) = recent {
                let age = obs.tick.saturating_sub(t.seen_tick) as f32 * TICK_S;
                let guess = [
                    t.pos[0] + t.vel[0] * age.min(0.3),
                    t.pos[1] + t.vel[1] * age.min(0.3),
                    t.pos[2] + 50.0,
                ];
                look = Some(look_angles(eye, guess));
                want_ads = me.weapon_time_ms <= SCOPE_LEAD_MS;
                self.note = "watch:lost";
            } else if let Some((yaw, pitch, cover)) = self.choose_look(obs) {
                let target = match self.look {
                    Some(cur) if obs.tick < self.look_since + LOOK_DWELL_TICKS => cur,
                    Some(cur) if angle_subtract(yaw, cur).abs() < 1.0 => cur,
                    _ => {
                        self.look_since = obs.tick;
                        yaw
                    }
                };
                self.look = Some(target);
                let turn =
                    angle_subtract(target, me.viewangles[1]).clamp(-LOOK_TURN_DEG, LOOK_TURN_DEG);
                look = Some([pitch, me.viewangles[1] + turn]);
                let since = obs.tick.saturating_sub(self.peek_from);
                if since >= PEEK_TICKS + PEEK_GAP_TICKS && cover >= self.params.peek_frac {
                    self.peek_from = obs.tick;
                }
                let peek =
                    obs.tick.saturating_sub(self.peek_from) < PEEK_TICKS && me.weapon_time_ms <= 0;
                want_ads = peek;
                if cover >= self.params.hold_frac {
                    self.note = if peek { "hold:peek" } else { "hold" };
                } else {
                    self.note = if peek { "hunt:peek" } else { "hunt" };
                }
            } else {
                self.note = "hunt:blind";
            }
            if !self.note.starts_with("hold") && self.note != "watch:lost" {
                if let Some(goal) = self.escape_target(me.origin, ctx.world, ctx.nav) {
                    move_to = Some(goal);
                    self.note = "escape";
                } else {
                    move_to = self.hunt_move(obs, ctx.world, ctx.nav, ctx.astar_budget);
                }
                if obs.tick.saturating_sub(self.progress.1) > 50 {
                    if dist_xy(me.origin, self.progress.0) < 32.0 {
                        self.path.clear();
                        self.route_work.cancel();
                        self.escape = None;
                        if let Some((g, _)) = self.goal.take() {
                            self.bad_goals.push((g, obs.tick + 200));
                        }
                        jump = true;
                    }
                    self.progress = (me.origin, obs.tick);
                }
            } else {
                self.progress = (me.origin, obs.tick);
            }
            let quiet = recent.is_none();
            if quiet
                && me.weapon_action == WeaponAction::Ready
                && me.ammo_stock > 0
                && (me.ammo_clip == 0 || (self.reload_after_kill && me.ammo_clip < 5))
            {
                cmd.buttons |= buttons::RELOAD;
                self.reload_after_kill = false;
            }
        }
        if me.weapon_action == WeaponAction::Reloading || obs.tick < self.ads_rest_until {
            want_ads = false;
        }
        if want_ads && self.ads_streak >= ADS_MAX_TICKS {
            want_ads = false;
            attack = false;
            self.ads_rest_until = obs.tick + ADS_REST_TICKS;
            self.note = "scope:rest";
            if self.kill_check.is_some_and(|(t, _, _)| t == obs.tick) {
                self.kill_check = None;
            }
        }
        self.ads_streak = if want_ads { self.ads_streak + 1 } else { 0 };

        let [pitch, yaw] = look.unwrap_or([me.viewangles[0], me.viewangles[1]]);
        let pitch = pitch.clamp(-70.0, 70.0);
        cmd.angles = encode_viewangles([pitch, yaw, 0.0], me.delta_angles);
        if let Some(goal) = move_to {
            let wish = [goal[0] - me.origin[0], goal[1] - me.origin[1]];
            let (f, r) = wish_to_move(yaw, wish);
            cmd.forwardmove = f;
            cmd.rightmove = r;
        }
        self.prev_move = cmd.forwardmove != 0 || cmd.rightmove != 0;
        if want_ads {
            cmd.buttons |= buttons::ADS;
        }
        if attack {
            cmd.buttons |= buttons::ATTACK;
        }
        if jump {
            cmd.buttons |= buttons::JUMP;
        }
        self.prev_attack = attack;
        cmd
    }
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
    [v[0] / len, v[1] / len, v[2] / len]
}

fn look_angles(from: [f32; 3], to: [f32; 3]) -> [f32; 2] {
    let a = vect_to_angles([to[0] - from[0], to[1] - from[1], to[2] - from[2]]);
    [angle_subtract(a[0], 0.0), a[1]]
}

fn wish_to_move(yaw_deg: f32, wish: [f32; 2]) -> (i8, i8) {
    let len = (wish[0] * wish[0] + wish[1] * wish[1]).sqrt();
    if len < 1.0 {
        return (0, 0);
    }
    let (forward, right) = yaw_vectors_2d(yaw_deg);
    let f = (wish[0] * forward[0] + wish[1] * forward[1]) / len;
    let r = (wish[0] * right[0] + wish[1] * right[1]) / len;
    let m = f.abs().max(r.abs()).max(1e-3);
    (
        (f / m * 127.0).round().clamp(-127.0, 127.0) as i8,
        (r / m * 127.0).round().clamp(-127.0, 127.0) as i8,
    )
}
