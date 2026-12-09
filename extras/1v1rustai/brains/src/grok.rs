//! Rust 1v1 sniper brain.
//!
//! `UserCmd` angles are absolute, so aim can settle in one tick. Bullet spread
//! uses the aimed cone only when `ads_fraction` is fully 1, and a snap or a
//! run before that inflates `aim_spread_scale`. A single-shot bolt also ignores
//! a held trigger until attack is released. The fight plan is: look at the
//! target, stand still through the ADS blend, fire one tick, release, then
//! strafe through the bolt.

use math_iw4::{angle_normalize_360, angle_subtract, vec_to_yaw, vect_to_angles, yaw_vectors_2d};
use playerstate_iw4::{UserCmd, buttons};
use sim::{ClientId, LifeSequence};

use bots::brain::{BotBrain, BrainContext, encode_viewangles};
use bots::nav::{self, PathError, RouteStep, RouteWork};
use bots::observation::{BotObservation, WeaponAction, WeaponClass};
use bots::query::{ObstacleKind, SightSample};

const KNIFE_IN: f32 = 92.0;
const PISTOL_IN: f32 = 190.0;
const PISTOL_WHILE_BOLT_IN: f32 = 280.0;
/// Ticks of small aim steps required before a sniper shot. The snap that
/// acquired the target has to fall out of the spread scale first.
const WAYPOINT_IN: f32 = 32.0;
const MEMORY_TICKS: u32 = 80;
const AIM_HEIGHTS: [f32; 4] = [50.0, 36.0, 62.0, 18.0];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Hunt,
    React,
    Investigate,
    Sniper,
    Pistol,
    Knife,
    Reload,
}

impl Mode {
    fn note(self) -> &'static str {
        match self {
            Self::Hunt => "hunt",
            Self::React => "react",
            Self::Investigate => "investigate",
            Self::Sniper => "sniper",
            Self::Pistol => "pistol",
            Self::Knife => "knife",
            Self::Reload => "reload",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AimLine {
    Open,
    Glass,
    Blocked,
    Denied,
}

#[derive(Clone, Copy, Debug)]
struct Track {
    id: ClientId,
    feet: [f32; 3],
    seen_tick: u32,
    vel: [f32; 3],
}

#[derive(Debug)]
pub struct Grok {
    life: Option<LifeSequence>,
    focus: Option<ClientId>,
    track: Option<Track>,
    primary: Option<u16>,
    sidearm: Option<u16>,
    route: Vec<RouteStep>,
    route_goal: Option<[f32; 3]>,
    route_work: RouteWork,
    roam: Option<[f32; 3]>,
    roam_gen: u32,
    repath_after: u32,
    scan_yaw: f32,
    last_aim_yaw: f32,
    last_aim_pitch: f32,
    /// Ticks spent at full ADS since the last drop. Spread decays here.
    ads_hold: u32,
    held_attack: bool,
    sent_melee: bool,
    side: i8,
    hurt_until: u32,
    react_yaw: f32,
    react_pitch: f32,
    react_until: u32,
    damage_event: u32,
    anchor: [f32; 3],
    stuck_ticks: u32,
    note: &'static str,
}

impl Grok {
    pub fn new(seed: u64) -> Self {
        Self {
            life: None,
            focus: None,
            track: None,
            primary: None,
            sidearm: None,
            route: Vec::new(),
            route_goal: None,
            route_work: RouteWork::default(),
            roam: None,
            roam_gen: (seed as u32) ^ 0x9e37,
            repath_after: 0,
            scan_yaw: (seed & 0xff) as f32 * (360.0 / 256.0),
            last_aim_yaw: 0.0,
            last_aim_pitch: 0.0,
            ads_hold: 0,
            held_attack: false,
            sent_melee: false,
            side: if seed & 1 == 0 { 1 } else { -1 },
            hurt_until: 0,
            react_yaw: 0.0,
            react_pitch: 0.0,
            react_until: 0,
            damage_event: 0,
            anchor: [0.0; 3],
            stuck_ticks: 0,
            note: "boot",
        }
    }

    fn reset_life(&mut self, obs: &BotObservation) {
        let side = self.side;
        let roam_gen = self.roam_gen;
        let yaw = obs.self_state.viewangles[1];
        *self = Self::new(0);
        self.life = Some(obs.self_state.life_sequence);
        self.side = side;
        self.roam_gen = roam_gen;
        self.scan_yaw = yaw;
        self.last_aim_yaw = yaw;
        self.last_aim_pitch = angle_subtract(obs.self_state.viewangles[0], 0.0);
        self.anchor = obs.self_state.origin;
        self.damage_event = obs.self_state.damage_event;
    }

    fn remember(&mut self, obs: &BotObservation) {
        let Some(contact) = obs.seen.iter().min_by(|a, b| {
            dist2(obs.self_state.origin, a.physical_origin)
                .total_cmp(&dist2(obs.self_state.origin, b.physical_origin))
        }) else {
            return;
        };
        let feet = contact.physical_origin;
        let vel = if let Some(prev) = self.track.filter(|t| t.id == contact.id) {
            let dt = obs.tick.saturating_sub(prev.seen_tick) as f32 * 0.05;
            if dt > 0.0 && dt < 0.4 {
                [
                    (feet[0] - prev.feet[0]) / dt,
                    (feet[1] - prev.feet[1]) / dt,
                    (feet[2] - prev.feet[2]) / dt,
                ]
            } else {
                [0.0; 3]
            }
        } else {
            [0.0; 3]
        };
        self.focus = Some(contact.id);
        self.track = Some(Track {
            id: contact.id,
            feet,
            seen_tick: obs.tick,
            vel,
        });
    }

    fn note_damage(&mut self, obs: &BotObservation) {
        if obs.self_state.damage_event == self.damage_event {
            return;
        }
        self.damage_event = obs.self_state.damage_event;
        self.hurt_until = obs.tick.saturating_add(8);
        if obs.self_state.damage_yaw == 255 {
            return;
        }
        self.react_yaw = obs.self_state.damage_yaw as f32 * (360.0 / 256.0);
        self.react_pitch = if obs.self_state.damage_pitch == 255 {
            0.0
        } else {
            angle_subtract(obs.self_state.damage_pitch as f32 * (360.0 / 256.0), 0.0)
                .clamp(-20.0, 20.0)
        };
        self.react_until = obs.tick.saturating_add(24);
    }

    fn guns(obs: &BotObservation) -> (Option<u16>, Option<u16>) {
        let mut primary = None;
        let mut sidearm = None;
        for slot in &obs.inventory {
            if !slot.facts.selectable {
                continue;
            }
            if slot.class == WeaponClass::Sniper {
                primary = Some(slot.weapon);
            } else if slot.facts.quick_select {
                sidearm = Some(slot.weapon);
            }
        }
        (primary, sidearm)
    }

    fn clip(obs: &BotObservation, weapon: Option<u16>) -> i32 {
        weapon
            .and_then(|id| obs.slot(id))
            .map_or(0, |slot| slot.clip)
    }

    fn mode(&self, obs: &BotObservation, dist: Option<f32>) -> Mode {
        let fresh = self
            .track
            .is_some_and(|t| obs.seen.iter().any(|c| c.id == t.id));
        let age = self
            .track
            .map(|t| obs.tick.saturating_sub(t.seen_tick))
            .unwrap_or(u32::MAX);
        let Some(dist) = dist.filter(|_| age <= MEMORY_TICKS) else {
            return if obs.tick < self.react_until {
                Mode::React
            } else {
                Mode::Hunt
            };
        };
        // A long walk onto the last contact is a free shot for whoever respawned
        // elsewhere. Hold the angle briefly, then scan again.
        if !fresh && age > 0 && age <= 15 {
            return Mode::Investigate;
        }
        if !fresh {
            return if obs.tick < self.react_until {
                Mode::React
            } else {
                Mode::Hunt
            };
        }
        if dist <= KNIFE_IN && Self::clip(obs, self.sidearm) > 0 {
            return Mode::Knife;
        }
        let sniper_clip = Self::clip(obs, self.primary);
        let side_clip = Self::clip(obs, self.sidearm);
        let bolt =
            obs.self_state.weapon_action == WeaponAction::Busy || obs.self_state.weapon_time_ms > 0;
        let want_pistol = side_clip > 0
            && (dist <= PISTOL_IN || (bolt && dist <= PISTOL_WHILE_BOLT_IN) || sniper_clip == 0);
        if want_pistol {
            return Mode::Pistol;
        }
        let sniper_stock = self
            .primary
            .and_then(|id| obs.slot(id))
            .map_or(0, |slot| slot.stock);
        if sniper_clip == 0 && sniper_stock > 0 {
            return Mode::Reload;
        }
        Mode::Sniper
    }

    fn aim_point(&self, ctx: &mut BrainContext<'_>, track: Track) -> ([f32; 3], AimLine) {
        // Movement is integrated before the shot in the same tick, so aim one
        // tick ahead of the last observed velocity.
        let feet = [
            track.feet[0] + track.vel[0] * 0.05,
            track.feet[1] + track.vel[1] * 0.05,
            track.feet[2] + track.vel[2] * 0.05,
        ];
        let eye = ctx.obs.eye();
        let me = ctx.obs.self_state.id;
        let mut best_point = [feet[0], feet[1], feet[2] + AIM_HEIGHTS[0]];
        let mut best = AimLine::Denied;
        for height in AIM_HEIGHTS {
            let point = [feet[0], feet[1], feet[2] + height];
            let line = classify(ctx.world.shot_ray(eye, point, me), track.id);
            if line == AimLine::Open {
                return (point, AimLine::Open);
            }
            if rank(line) > rank(best) {
                best = line;
                best_point = point;
            }
        }
        (best_point, best)
    }

    fn ensure_route(&mut self, ctx: &mut BrainContext<'_>, dest: [f32; 3]) {
        let pending = self.route_work.is_active();
        let goal_moved = self
            .route_goal
            .is_none_or(|goal| dist2(goal, dest) > 64.0 * 64.0);
        let need = pending || self.route.is_empty() || goal_moved;
        if !need || (!pending && ctx.obs.tick < self.repath_after) {
            return;
        }
        let Some(graph) = ctx.nav.filter(|graph| !graph.is_empty()) else {
            self.route.clear();
            self.route_goal = Some(dest);
            return;
        };
        // `find_route_resumable` is generic over a sized `WorldQuery`.
        // `&mut dyn WorldQuery` is sized and implements the trait, so pass
        // a reborrow of the context's object rather than the object itself.
        let origin = ctx.obs.self_state.origin;
        let mut world = &mut *ctx.world;
        match nav::find_route_resumable(
            &mut world,
            graph,
            origin,
            dest,
            None,
            ctx.astar_budget,
            &mut self.route_work,
        ) {
            Ok(path) => {
                self.route = path;
                self.route_goal = Some(dest);
            }
            Err(PathError::BudgetExhausted { .. }) => {}
            Err(_) => {
                self.route.clear();
                self.route_goal = None;
                self.roam = None;
                self.route_work.cancel();
                self.repath_after = ctx.obs.tick.saturating_add(10);
                self.roam_gen = self.roam_gen.wrapping_add(1);
            }
        }
    }

    fn advance_route(&mut self, origin: [f32; 3]) -> Option<[f32; 3]> {
        while self
            .route
            .first()
            .is_some_and(|step| dist2(origin, step.position) <= WAYPOINT_IN * WAYPOINT_IN)
        {
            self.route.remove(0);
        }
        self.route.first().map(|step| step.position)
    }

    fn pick_roam(&mut self, ctx: &BrainContext<'_>) -> Option<[f32; 3]> {
        if let Some(goal) = self.roam
            && dist2(ctx.obs.self_state.origin, goal) > 96.0 * 96.0
        {
            return Some(goal);
        }
        self.roam_gen = self.roam_gen.wrapping_add(1);
        let salt = ctx.obs.self_state.id.0 ^ self.roam_gen;
        let next = ctx
            .nav
            .filter(|graph| !graph.is_empty())
            .and_then(|graph| nav::roam_node(graph, ctx.obs.self_state.origin, salt));
        self.roam = next;
        self.route.clear();
        self.route_goal = None;
        next
    }
}

impl BotBrain for Grok {
    fn kind(&self) -> &'static str {
        "grok"
    }

    fn focus_target(&self) -> Option<ClientId> {
        self.focus
    }

    fn on_inactive(&mut self) {
        self.route.clear();
        self.route_work.cancel();
        self.track = None;
        self.focus = None;
        self.held_attack = false;
        self.sent_melee = false;
        self.note = "dead";
    }

    fn debug_note(&self) -> Option<&str> {
        Some(self.note)
    }

    fn think(&mut self, ctx: &mut BrainContext<'_>) -> UserCmd {
        let obs = ctx.obs;
        if self.life != Some(obs.self_state.life_sequence) {
            self.reset_life(obs);
        }
        self.remember(obs);
        self.note_damage(obs);
        let (primary, sidearm) = Self::guns(obs);
        self.primary = primary.or(self.primary);
        self.sidearm = sidearm.or(self.sidearm);

        let track = self
            .track
            .filter(|t| obs.tick.saturating_sub(t.seen_tick) <= MEMORY_TICKS);
        let dist = track.map(|t| dist(obs.self_state.origin, t.feet));
        let mode = self.mode(obs, dist);
        self.note = mode.note();

        let (look, line) = if let Some(track) = track.filter(|_| {
            matches!(
                mode,
                Mode::Sniper | Mode::Pistol | Mode::Knife | Mode::Investigate | Mode::Reload
            )
        }) {
            self.aim_point(ctx, track)
        } else {
            ([0.0; 3], AimLine::Denied)
        };

        let (pitch, yaw) = match mode {
            Mode::Sniper | Mode::Pistol | Mode::Knife | Mode::Investigate | Mode::Reload
                if track.is_some() =>
            {
                let ang = angles_to(ctx.obs.eye(), look);
                (ang[0], ang[1])
            }
            Mode::React => {
                let yaw = if ctx.obs.tick + 12 >= self.react_until {
                    self.react_yaw + 180.0
                } else {
                    self.react_yaw
                };
                (self.react_pitch, angle_normalize_360(yaw))
            }
            Mode::Hunt
            | Mode::Investigate
            | Mode::Sniper
            | Mode::Pistol
            | Mode::Knife
            | Mode::Reload => {
                let vel = ctx.obs.self_state.velocity;
                let speed = (vel[0] * vel[0] + vel[1] * vel[1]).sqrt();
                self.scan_yaw = angle_normalize_360(self.scan_yaw + 8.0);
                let yaw = if speed > 50.0 {
                    let sweep = (ctx.obs.tick % 24) as f32 * 5.0 - 60.0;
                    angle_normalize_360(vec_to_yaw(vel[0], vel[1]) + sweep)
                } else {
                    self.scan_yaw
                };
                (scan_pitch(ctx.obs.tick), yaw)
            }
        };
        self.last_aim_yaw = yaw;
        self.last_aim_pitch = pitch;

        let view_yaw_err = angle_subtract(yaw, ctx.obs.self_state.viewangles[1]).abs();
        let view_pitch_err = angle_subtract(pitch, ctx.obs.self_state.viewangles[0]).abs();
        let tol = hit_tol(dist.unwrap_or(800.0));
        let aligned = view_yaw_err <= tol && view_pitch_err <= tol;
        let ads_full = ctx.obs.self_state.ads_fraction >= 0.999;
        if ads_full {
            self.ads_hold = self.ads_hold.saturating_add(1);
        } else {
            self.ads_hold = 0;
        }
        let hand_ready = ctx.obs.self_state.weapon_action == WeaponAction::Ready
            && ctx.obs.self_state.weapon_time_ms <= 0
            && ctx.obs.self_state.ammo_clip > 0;
        let want = wanted_weapon(mode, self.primary, self.sidearm);
        let holding = want.is_none_or(|id| ctx.obs.self_state.weapon == id);
        let fresh = track.is_some_and(|t| ctx.obs.seen.iter().any(|c| c.id == t.id));
        let shot_ok = matches!(line, AimLine::Open | AimLine::Glass);
        // Current view already matches the aim point, so this tick is not the
        // snap. Full ADS for a few ticks lets spread decay while we strafe.
        let sniper_fire = mode == Mode::Sniper
            && fresh
            && holding
            && hand_ready
            && aligned
            && ads_full
            && self.ads_hold >= 4
            && shot_ok
            && !self.held_attack;
        let pistol_close = dist.is_some_and(|d| d <= 140.0);
        let pistol_aligned = view_yaw_err <= tol.max(3.5) && view_pitch_err <= tol.max(3.5);
        let pistol_fire = mode == Mode::Pistol
            && fresh
            && holding
            && hand_ready
            && pistol_aligned
            && shot_ok
            && !self.held_attack
            && (self.ads_hold >= 2 || pistol_close);
        let fire = sniper_fire || pistol_fire;
        self.held_attack = fire;
        self.note = match mode {
            Mode::Sniper if fire => "sniper-fire",
            Mode::Sniper if !shot_ok => "sniper-block",
            Mode::Sniper if !ads_full => "sniper-ads",
            Mode::Sniper if !aligned => "sniper-aim",
            Mode::Sniper => "sniper-wait",
            other => other.note(),
        };

        let melee_range = dist.is_some_and(|d| d <= KNIFE_IN + 36.0);
        let ads_blocks_knife = ctx.obs.self_state.ads_fraction > 0.02
            && ctx.obs.self_state.weapon_class == WeaponClass::Sniper;
        let melee = mode == Mode::Knife
            && fresh
            && holding
            && hand_ready
            && melee_range
            && !ads_blocks_knife
            && view_yaw_err < 20.0
            && !self.sent_melee;
        self.sent_melee = melee;

        let (forward, right, sprint) = self.locomotion(ctx, mode, track, shot_ok, dist);

        if (forward != 0 || right != 0)
            && dist2(ctx.obs.self_state.origin, self.anchor) < 12.0 * 12.0
        {
            self.stuck_ticks = self.stuck_ticks.saturating_add(1);
        } else {
            self.anchor = ctx.obs.self_state.origin;
            self.stuck_ticks = 0;
        }
        let unstick =
            self.stuck_ticks >= 25 && matches!(mode, Mode::Hunt | Mode::Investigate | Mode::React);
        if unstick {
            self.stuck_ticks = 0;
            self.route.clear();
            self.roam = None;
            self.route_work.cancel();
        } else if self.stuck_ticks >= 8 && matches!(mode, Mode::Sniper | Mode::Pistol | Mode::Knife)
        {
            self.side = -self.side;
            self.stuck_ticks = 0;
        }

        let weapon = want.unwrap_or(ctx.obs.self_state.weapon);
        let mut cmd = UserCmd {
            angles: encode_viewangles([pitch, yaw, 0.0], ctx.obs.self_state.delta_angles),
            forwardmove: forward,
            rightmove: right,
            weapon,
            weapon_mapped: weapon,
            ..UserCmd::default()
        };
        if fire {
            cmd.buttons |= buttons::ATTACK;
        }
        let aim_ads = match mode {
            Mode::Sniper | Mode::Reload => true,
            Mode::Pistol => !pistol_close,
            Mode::Knife | Mode::Hunt | Mode::React | Mode::Investigate => false,
        };
        if aim_ads && holding {
            cmd.buttons |= buttons::ADS;
        }
        if melee {
            cmd.buttons |= buttons::MELEE_CHARGE;
            if let Some(track) = track {
                let dx = track.feet[0] - ctx.obs.self_state.origin[0];
                let dy = track.feet[1] - ctx.obs.self_state.origin[1];
                let flat = (dx * dx + dy * dy).sqrt();
                if flat > 64.0 {
                    cmd.melee_charge_yaw = vec_to_yaw(dx, dy);
                    cmd.melee_charge_dist = flat.min(255.0) as u8;
                }
            }
        }
        if sprint {
            cmd.buttons |= buttons::SPRINT;
        }
        if mode == Mode::Reload && hand_ready {
            cmd.buttons |= buttons::RELOAD;
        }
        if unstick {
            cmd.buttons |= buttons::JUMP;
        }
        if ctx.obs.tick.is_multiple_of(6) {
            self.side = -self.side;
        }
        cmd
    }
}

impl Grok {
    fn locomotion(
        &mut self,
        ctx: &mut BrainContext<'_>,
        mode: Mode,
        track: Option<Track>,
        shot_ok: bool,
        dist: Option<f32>,
    ) -> (i8, i8, bool) {
        let origin = ctx.obs.self_state.origin;
        let yaw = self.last_aim_yaw;
        if matches!(mode, Mode::Sniper | Mode::Pistol) {
            // Full ADS does not add spread from movement, so strafe the whole
            // duel. A blocked shot steps forward to change the angle.
            let forward = if shot_ok { 0 } else { 90 };
            return (forward, self.side.saturating_mul(127), false);
        }
        if mode == Mode::Knife {
            let Some(track) = track else {
                return (0, 0, false);
            };
            let (f, r) = wish_to_move(yaw, [track.feet[0] - origin[0], track.feet[1] - origin[1]]);
            let sprint = dist.is_some_and(|d| d > 140.0) && f > 100 && r.abs() < 40;
            return (f, r, sprint);
        }
        if mode == Mode::Investigate {
            return (0, self.side.saturating_mul(90), false);
        }
        let chase = track.filter(|t| {
            let age = ctx.obs.tick.saturating_sub(t.seen_tick);
            // Don't run straight back at someone who just shot us.
            ctx.obs.tick >= self.hurt_until && (1..80).contains(&age)
        });
        let dest = if let Some(track) = chase {
            Some(track.feet)
        } else {
            self.pick_roam(ctx)
        };
        let Some(dest) = dest else {
            return (0, 0, false);
        };
        self.ensure_route(ctx, dest);
        let step = self.advance_route(origin).unwrap_or(dest);
        let (f, r) = wish_to_move(yaw, [step[0] - origin[0], step[1] - origin[1]]);
        let sprint = mode == Mode::Hunt && f > 100 && r.abs() < 45;
        (f, r, sprint)
    }
}

fn wanted_weapon(mode: Mode, primary: Option<u16>, sidearm: Option<u16>) -> Option<u16> {
    match mode {
        Mode::Pistol | Mode::Knife => sidearm.or(primary),
        Mode::Sniper | Mode::Reload | Mode::Investigate | Mode::Hunt | Mode::React => {
            primary.or(sidearm)
        }
    }
}

fn classify(sample: Result<SightSample, bots::query::QueryDenied>, enemy: ClientId) -> AimLine {
    match sample {
        Ok(SightSample::Clear) => AimLine::Open,
        Ok(SightSample::HitPlayer { client, .. }) if client == enemy => AimLine::Open,
        Ok(SightSample::Blocked {
            obstacle: ObstacleKind::Glass,
            ..
        }) => AimLine::Glass,
        Ok(SightSample::HitPlayer { .. } | SightSample::Blocked { .. }) => AimLine::Blocked,
        Ok(SightSample::Unknown) | Err(_) => AimLine::Denied,
    }
}

fn rank(line: AimLine) -> u8 {
    match line {
        AimLine::Denied => 0,
        AimLine::Blocked => 1,
        AimLine::Glass => 2,
        AimLine::Open => 3,
    }
}

fn angles_to(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let mut angles = vect_to_angles([to[0] - from[0], to[1] - from[1], to[2] - from[2]]);
    angles[0] = angle_subtract(angles[0], 0.0).clamp(-85.0, 85.0);
    angles[2] = 0.0;
    angles
}

fn hit_tol(dist: f32) -> f32 {
    (16.0 / dist.max(48.0)).atan().to_degrees().clamp(0.45, 5.0)
}

fn scan_pitch(tick: u32) -> f32 {
    match (tick / 12) % 3 {
        0 => -7.0,
        1 => 6.0,
        _ => 16.0,
    }
}

#[cfg(test)]
fn brake_move(yaw: f32, velocity: [f32; 3]) -> (i8, i8) {
    let speed2 = velocity[0] * velocity[0] + velocity[1] * velocity[1];
    if speed2 < 30.0 * 30.0 {
        return (0, 0);
    }
    wish_to_move(yaw, [-velocity[0], -velocity[1]])
}

fn wish_to_move(yaw_deg: f32, wish: [f32; 2]) -> (i8, i8) {
    let len = (wish[0] * wish[0] + wish[1] * wish[1]).sqrt();
    if len < 1.0 {
        return (0, 0);
    }
    let (forward, right) = yaw_vectors_2d(yaw_deg);
    let f = (wish[0] * forward[0] + wish[1] * forward[1]) / len;
    let r = (wish[0] * right[0] + wish[1] * right[1]) / len;
    (
        (f * 127.0).round().clamp(-127.0, 127.0) as i8,
        (r * 127.0).round().clamp(-127.0, 127.0) as i8,
    )
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    dist2(a, b).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_wish_is_full_ahead() {
        let (forward, right) = yaw_vectors_2d(40.0);
        let (f, r) = wish_to_move(40.0, [forward[0] * 80.0, forward[1] * 80.0]);
        assert_eq!(f, 127);
        assert_eq!(r, 0);
        let (f, r) = wish_to_move(40.0, [right[0] * 80.0, right[1] * 80.0]);
        assert_eq!(f, 0);
        assert_eq!(r, 127);
    }

    #[test]
    fn brake_opposes_velocity() {
        let (f, _) = brake_move(0.0, [200.0, 0.0, 0.0]);
        assert!(f < 0, "counter-strafe should reverse a forward run");
        assert_eq!(brake_move(0.0, [0.0, 0.0, 0.0]), (0, 0));
    }

    #[test]
    fn aimed_pitch_stays_inside_the_clamp() {
        let up = angles_to([0.0, 0.0, 60.0], [10.0, 0.0, 400.0]);
        assert!(up[0] <= 85.0 && up[0] >= -85.0);
    }
}
