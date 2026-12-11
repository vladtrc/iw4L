use bots::{BotBrain, BrainContext, SightSample, WalkSample, encode_viewangles};
use math_iw4::{angle_subtract, yaw_vectors_2d};
use playerstate_iw4::{UserCmd, buttons};

type Point = [f32; 3];

// FFA starts from mp_rust. The third coordinate is the spawn marker, before settling.
const STARTS: [Point; 17] = [
    [555.0, 13.0, -210.0],
    [-458.0, -213.5, -206.0],
    [1629.5, -212.5, -210.0],
    [1631.0, 1800.0, -210.0],
    [-459.0, 1797.5, -231.5],
    [740.5, 1807.0, -213.5],
    [-264.5, 910.5, -213.5],
    [1631.0, 757.5, -221.5],
    [954.0, 550.0, -235.5],
    [426.0, 926.0, -227.5],
    [718.0, 926.0, -195.5],
    [1010.0, 862.0, -219.5],
    [-266.0, 1506.0, -227.5],
    [-122.0, 38.0, -235.5],
    [1001.0, -218.5, -231.5],
    [519.0, 562.5, -231.5],
    [1630.0, 1067.5, -219.5],
];

// Two likely first-contact directions per 250-unit cell, learned from
// 12 games of offline self-play. Yaw indices use the same 16 sectors as
// the lane probes. Rows start at y=-200, columns at x=-400.
#[rustfmt::skip]
const CONTACTS: [[[u8; 2]; 9]; 9] = [
    [[2, 5], [2, 5], [2, 5], [4, 1], [4, 7], [4, 7], [5, 8], [6, 3], [6, 9]],
    [[2, 15], [1, 4], [3, 0], [4, 1], [4, 7], [4, 7], [5, 8], [6, 9], [7, 4]],
    [[1, 4], [1, 4], [4, 1], [4, 1], [5, 2], [4, 8], [8, 4], [8, 5], [8, 5]],
    [[0, 3], [0, 3], [15, 4], [4, 0], [5, 0], [9, 2], [9, 4], [8, 5], [7, 10]],
    [[0, 3], [0, 13], [14, 1], [1, 14], [11, 1], [11, 8], [7, 10], [7, 10], [7, 10]],
    [[0, 13], [0, 13], [1, 12], [1, 11], [11, 1], [9, 12], [7, 10], [8, 11], [8, 11]],
    [[0, 13], [0, 13], [0, 12], [0, 11], [10, 15], [9, 12], [8, 11], [8, 11], [8, 11]],
    [[14, 1], [14, 1], [0, 12], [12, 0], [14, 11], [10, 13], [9, 12], [9, 12], [10, 7]],
    [[15, 12], [15, 12], [12, 15], [12, 15], [13, 10], [13, 10], [10, 13], [10, 7], [10, 13]],
];

fn flat(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn bearing(a: Point, b: Point) -> f32 {
    (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees()
}

fn above(mut p: Point, z: f32) -> Point {
    p[2] += z;
    p
}

#[derive(Debug, Default)]
struct Patrol {
    goal: Option<Point>,
    path: Vec<bots::RouteStep>,
    work: bots::RouteWork,
    anchor: Point,
    stalled: u32,
    visits: [u32; 17],
    escape: f32,
}

impl Patrol {
    // Reverse the completed route so consuming a step is a pop. Keep the
    // pending request across ticks when the shared budget is exhausted.
    fn steer(
        &mut self,
        ctx: &mut BrainContext<'_>,
        salt: u32,
        track: Option<Point>,
    ) -> (f32, bool) {
        let p = ctx.obs.self_state.origin;
        let t = ctx.obs.tick;
        if flat(self.anchor, p) > 38. {
            self.anchor = p;
            self.stalled = 0;
        } else {
            self.stalled += 1;
        }
        for (i, &s) in STARTS.iter().enumerate() {
            if flat(s, p) < 90. {
                self.visits[i] = t;
            }
        }
        if self.stalled > 23 {
            if self.stalled == 24 {
                let reverse = ctx.obs.self_state.viewangles[1]
                    + 130.
                    + (salt.wrapping_add(t * 37) % 120) as f32;
                self.escape = reverse;
                let mut best = 0.;
                for i in 0..12 {
                    let yaw = 30. * i as f32;
                    let a = yaw.to_radians();
                    let from = above(p, 9.);
                    let end = [p[0] + 110. * a.cos(), p[1] + 110. * a.sin(), from[2]];
                    if let Ok(hit) = ctx.world.hull_trace(from, end) {
                        let score = hit.fraction + 0.1 * (yaw - reverse).to_radians().cos();
                        if score > best {
                            best = score;
                            self.escape = yaw;
                        }
                    }
                }
                self.path.clear();
                self.work.cancel();
                self.goal = None;
            }
            if self.stalled > 36 {
                self.stalled = 0;
            }
            return (self.escape, false);
        }
        if self.goal.is_some_and(|g| flat(g, p) < 55.) {
            self.goal = None;
        }
        if let Some(q) = track.filter(|&q| flat(q, p) > 20.)
            && self.goal.is_none_or(|g| flat(q, g) > 24.)
        {
            self.goal = Some(q);
            self.path.clear();
            self.work.cancel();
        }
        if self.goal.is_none() {
            self.goal = STARTS
                .iter()
                .enumerate()
                .max_by_key(|&(i, &s)| {
                    let d = flat(s, p);
                    // Break ties reproducibly without resetting a random stream at spawn.
                    let noise =
                        (salt ^ (i as u32 * 317 + t / 60).wrapping_mul(2_654_435_761)) % 630;
                    (t - self.visits[i]).min(900) as i32 * 3 + noise as i32
                        - (d - 1050.).abs() as i32
                        - if d < 300. { 3000 } else { 0 }
                })
                .map(|(_, s)| *s);
            self.path.clear();
            self.work.cancel();
        }
        let mut goal = self.goal.unwrap_or(STARTS[9]);
        // The small southern enclosure is a separate baked component. Its
        // eastern lip is traversable in both directions by a standing player.
        let inside =
            |q: Point| q[0] > 527. && q[0] < 766. && q[1] < 46. && q[1] > -207. && q[2] < -175.;
        let lip = [766., -4., -216.];
        if inside(p) != inside(goal) {
            if (flat(p, lip) < 62. && p[0] > 760. && p[1].abs() < 32.) || inside(p) {
                self.path.clear();
                self.work.cancel();
                let exit = if inside(p) {
                    [823., -4., -233.]
                } else {
                    [693., -4., -226.]
                };
                return (bearing(p, exit), self.stalled == 10);
            }
            goal = [816., 0., -234.];
        }
        if self.path.is_empty()
            && let Some(nav) = ctx.nav
        {
            // Some spawn markers float more than one step above the surface.
            let support = bots::nav::nearest_within(nav, goal, 35.)
                .map_or(goal, |node| nav.nodes[node as usize]);
            match bots::find_route_resumable(
                &mut ctx.world,
                nav,
                p,
                support,
                None,
                ctx.astar_budget,
                &mut self.work,
            ) {
                Ok(mut path) => {
                    path.reverse();
                    self.path = path;
                }
                Err(bots::PathError::BudgetExhausted { .. }) => {}
                Err(_) => {
                    if let Some(i) = STARTS.iter().position(|&s| Some(s) == self.goal) {
                        self.visits[i] = t;
                    }
                    self.goal = None;
                }
            }
        }
        while self
            .path
            .last()
            .is_some_and(|s| flat(s.position, p) < 21. && (s.position[2] - p[2]).abs() < 40.)
        {
            self.path.pop();
        }
        // Cut corners only when the standing hull can actually pass.
        for n in (1..self.path.len().min(5)).rev() {
            let q = self.path[self.path.len() - 1 - n].position;
            if (q[2] - p[2]).abs() < 21.
                && matches!(ctx.world.walk_hull(p, q), Ok(WalkSample::Clear))
            {
                self.path.truncate(self.path.len() - n);
                break;
            }
        }
        let next = self.path.last().map_or(goal, |s| s.position);
        if flat(p, next) > 240. {
            self.path.clear();
        }
        (bearing(p, next), self.stalled == 13)
    }
}

const BASE: Point = [600., 979., -202.];
#[derive(Debug, Default, PartialEq)]
enum Tower {
    #[default]
    Ground,
    Climb,
    Watch,
    Descend,
}

#[derive(Debug, Default)]
pub struct Meridian {
    salt: u32,
    patrol: Patrol,
    last: Option<(u32, Point)>,
    motion: Option<Point>,
    previous_height: f32,
    look: f32,
    swept: [u32; 16],
    next_scan: u32,
    damage: u32,
    ads: u32,
    held: bool,
    rest: u32,
    attack: bool,
    tower: Tower,
    tower_time: u32,
    tower_cooldown: u32,
    spawned: Option<u32>,

    selected: u16,
    no_scope: u32,
    melee_until: u32,
    note: &'static str,
}

impl Meridian {
    pub fn new(seed: u64) -> Self {
        Self {
            salt: seed as u32,
            ..Self::default()
        }
    }

    // Choose a view sector by its free sight lines, biased toward the interior.
    fn scan(&mut self, ctx: &mut BrainContext<'_>, course: f32) -> f32 {
        let me = ctx.obs.self_state;
        let t = ctx.obs.tick;
        if me.damage_event != self.damage && me.damage_yaw != 255 {
            self.look = me.damage_yaw as f32 * 360. / 256. + 180.;
            self.next_scan = t + 10;
        }
        if t >= self.next_scan {
            let eye = ctx.obs.eye();
            let center = bearing(eye, [580., 800., 0.]);
            let mut lanes = [0.; 16];
            for (i, lane) in lanes.iter_mut().enumerate() {
                let a = (i as f32 * 22.5).to_radians();
                let end = [eye[0] + 1700. * a.cos(), eye[1] + 1700. * a.sin(), -182.];
                *lane = match ctx.world.sight_ray(eye, end, me.id) {
                    Ok(SightSample::Clear) => 1.,
                    Ok(SightSample::Blocked { fraction, .. }) => fraction,
                    // A missing probe is not a wall. Use a neutral range
                    // estimate for unmeasured directions.
                    _ => 0.35,
                };
            }
            // Favour the widest unexamined lane. Remember the sectors
            // inside the actual view cone rather than the desired heading.
            for (i, swept) in self.swept.iter_mut().enumerate() {
                if angle_subtract(i as f32 * 22.5, me.viewangles[1]).abs() < 43. {
                    *swept = t;
                }
            }
            // Prefer directions with frequent contacts when more than
            // one lane is open. Keep scanning even in sparse cells.
            let x = ((eye[0] + 400.) / 250.).round().clamp(0., 8.) as usize;
            let y = ((eye[1] + 200.) / 250.).round().clamp(0., 8.) as usize;
            let [main, alt] = CONTACTS[y][x];
            let previous = self.look;
            let mut best = f32::NEG_INFINITY;
            for i in 0..16 {
                let yaw = i as f32 * 22.5;
                let sector = [(i + 15) % 16, i, (i + 1) % 16]
                    .into_iter()
                    .map(|j| {
                        let age = (t - self.swept[j]).min(30) as f32;
                        (0.25 + lanes[j]) * (0.55 + age * 0.055)
                    })
                    .sum::<f32>();
                let alignment =
                    |k: u8| (1. - angle_subtract(yaw, f32::from(k) * 22.5).abs() / 55.).max(0.);
                let score = sector * (0.75 + alignment(main) * 0.82 + alignment(alt) * 0.65)
                    + 0.35 * (center - yaw).to_radians().cos()
                    + 0.35 * (course - yaw).to_radians().cos()
                    - if angle_subtract(yaw, previous).abs() < 47. {
                        0.25
                    } else {
                        0.
                    };
                if score > best {
                    best = score;
                    self.look = yaw;
                }
            }
            self.next_scan = t + 4;
        }
        me.viewangles[1] + angle_subtract(self.look, me.viewangles[1]).clamp(-32., 32.)
    }

    // West face of the central ladder. Keep looking up and reverse
    // forwardmove to descend: reversing pitch as well would climb again.
    fn traverse(
        &mut self,
        obs: &bots::BotObservation,
        seek_tower: bool,
        cmd: &mut UserCmd,
    ) -> bool {
        let t = obs.tick;
        let me = obs.self_state;
        let p = me.origin;
        if self.tower == Tower::Ground
            && obs.seen.is_empty()
            && seek_tower
            && flat(p, BASE) < 24.
            && p[2] < -170.
        {
            self.tower = Tower::Climb;
            self.tower_time = t;
            self.patrol = Patrol::default();
        }
        if self.tower != Tower::Ground {
            if self.tower == Tower::Climb && p[2] > 265. && p[0] > 687. {
                self.tower = Tower::Watch;
                self.tower_time = t;
            }
            if self.tower == Tower::Watch
                && ((t - self.tower_time > 95 && obs.seen.is_empty()) || t - self.tower_time >= 150)
            {
                self.tower = Tower::Descend;
                self.tower_time = t;
            }
            if (self.tower == Tower::Descend && (p[2] < -175. || p[0] < 565.))
                || t - self.tower_time > 155
            {
                self.tower = Tower::Ground;
                self.tower_cooldown = t + 1100;
            } else if self.tower != Tower::Watch {
                let up = self.tower == Tower::Climb;
                cmd.rightmove =
                    ((p[1] - 979.) * 10. + me.velocity[1] * 0.75).clamp(-100., 100.) as i8;
                cmd.forwardmove = if up { 127 } else { -110 };
                cmd.angles = encode_viewangles([-55., 0., 0.], me.delta_angles);
                self.note = if up { "climb" } else { "descend" };
                return true;
            }
        }

        false
    }

    fn engage(
        &mut self,
        ctx: &mut BrainContext<'_>,
        cmd: &mut UserCmd,
        ready: bool,
        then: u32,
        mut target: Point,
    ) -> (f32, f32, bool) {
        let obs = ctx.obs;
        let seen = obs.seen.first();
        let me = obs.self_state;
        let p = me.origin;
        let t = obs.tick;
        self.note = "track";
        let d = flat(p, target);
        let mut eye = obs.eye();
        // The arena advances clients in slot order. Only the earlier
        // slot has moved when our command is applied.
        let lead = if seen.is_some_and(|c| c.id.0 < me.id.0) {
            0.85
        } else {
            0.
        };
        let motion = self.motion.unwrap_or([0.; 3]);
        for i in 0..3 {
            target[i] += motion[i] * (lead + (t - then) as f32).min(3.);
            eye[i] += me.velocity[i] * 0.031;
        }
        // A shot resolves after the next stance update. Extrapolate the
        // four-tick transition between standing and crouching.
        if (40.1..59.9).contains(&me.view_height) {
            eye[2] += (me.view_height - self.previous_height).clamp(-6., 6.);
        }
        let mut height = 46.;
        if let Some(c) = seen {
            // Extend the ray beyond the visible position. Prefer
            // the middle of the visible upper body over its top edge.
            let origin = obs.eye();
            let extend = 1. + 32. / d.max(64.);
            let mut top = None;
            let mut best = f32::MAX;
            for h in [
                66., 61., 56., 51., 46., 41., 36., 31., 26., 21., 16., 11., 6.,
            ] {
                let point = above(c.origin, h);
                let end = std::array::from_fn(|i| origin[i] + (point[i] - origin[i]) * extend);
                match ctx.world.shot_ray(origin, end, me.id) {
                    Ok(SightSample::HitPlayer { client, .. }) if client == c.id => {
                        let highest = *top.get_or_insert(h);
                        let error = (h - highest * 0.76).abs();
                        if error < best {
                            best = error;
                            height = h;
                        }
                        if h <= highest * 0.76 {
                            break;
                        }
                    }
                    Err(_) => break,
                    _ => {}
                }
            }
        }
        let yaw = bearing(eye, target);
        let pitch = (eye[2] - target[2] - height)
            .atan2(flat(eye, target))
            .to_degrees();
        let mut scope = me.weapon_time_ms <= 180 && me.ammo_clip > 0;
        let side = if (t.wrapping_add(self.salt) / 13).is_multiple_of(2) {
            127
        } else {
            -127
        };
        if !scope {
            cmd.rightmove = side;
        }
        if scope && d > 160. && me.ads_fraction < 1. {
            cmd.buttons |= buttons::CROUCH;
        }
        // When the other client moves first, take a second observation
        // before committing at range. It gives us a displacement estimate.
        let aligned = me.ads_fraction >= 1. && (lead == 0. || self.motion.is_some());
        if seen.is_some() && !self.attack {
            if d < 70. && ready && t >= self.melee_until {
                self.melee_until = t + 25;
                cmd.buttons |= buttons::MELEE_CHARGE;
                cmd.forwardmove = 127;
                cmd.rightmove = 0;
                scope = false;
            } else if ready && (aligned || d < 115. || self.no_scope >= 14) {
                cmd.buttons |= buttons::ATTACK;
                self.note = "snap";
            }
        }
        if !scope && d > 140. {
            cmd.buttons |= buttons::PRONE;
        }
        self.next_scan = 0;

        (pitch, yaw, scope)
    }
}

impl BotBrain for Meridian {
    fn kind(&self) -> &'static str {
        "meridian"
    }

    fn debug_note(&self) -> Option<&str> {
        Some(self.note)
    }

    fn on_inactive(&mut self) {
        *self = Self::new(u64::from(self.salt));
    }

    fn think(&mut self, ctx: &mut BrainContext<'_>) -> UserCmd {
        let obs = ctx.obs;
        let me = obs.self_state;
        let p = me.origin;
        let t = obs.tick;
        // Traversal holsters the active slot. Keep requesting the original
        // rifle through the climb so the hand raises again on dismount.
        if self.selected == 0 {
            self.selected = me.weapon;
        }

        if me.weapon != 0
            && me.weapon == self.selected
            && me.ammo_clip == 0
            && me.ammo_stock == 0
            && let Some(slot) = obs
                .inventory
                .iter()
                .find(|s| s.weapon != self.selected && s.is_loaded_gun())
        {
            self.selected = slot.weapon;
        }
        let mut cmd = UserCmd {
            weapon: self.selected,
            weapon_mapped: self.selected,
            ..Default::default()
        };
        // Respawning late in the match is not a long search. The ladder
        // leaves us unarmed, so try it only after a quiet spell this life
        // or to investigate an elevated contact.
        let spawned = *self.spawned.get_or_insert(t);
        let seek_tower = t >= self.tower_cooldown
            && self.last.map_or(t - spawned > 1050, |(then, q)| {
                t - then > 950 || (q[2] > 150. && t - then < 150)
            })
            && flat(p, BASE) < 245.
            && p[0] < 650.;
        if self.traverse(obs, seek_tower, &mut cmd) {
            return cmd;
        }
        let seen = obs.seen.first();
        if let Some(c) = seen {
            self.motion = self
                .last
                .filter(|&(then, q)| then + 1 == t && flat(q, c.origin) < 22.)
                .map(|(_, q)| std::array::from_fn(|i| c.origin[i] - q[i]));
            self.last = Some((t, c.origin));
        }
        let recent = self
            .last
            .filter(|(then, _)| t - then < if me.weapon_time_ms > 300 { 5 } else { 12 });
        let mut pitch = 0.;
        let mut yaw;
        let ready = me.weapon_time_ms <= 50 && me.weapon_action.is_settled() && me.ammo_clip > 0;
        let mut scope = false;
        if let Some((then, target)) = recent {
            (pitch, yaw, scope) = self.engage(ctx, &mut cmd, ready, then, target);
        } else {
            self.note = "patrol";
            let track = self.last.filter(|(then, _)| t - then < 80).map(|(_, q)| q);
            let track = if seek_tower { Some(BASE) } else { track };
            let (course, jump) = if self.tower == Tower::Watch {
                (0., false)
            } else {
                self.patrol.steer(ctx, self.salt, track)
            };
            yaw = if self.tower == Tower::Watch {
                me.viewangles[1]
            } else {
                self.scan(ctx, course)
            };
            let (forward, right) = yaw_vectors_2d(yaw - course);
            cmd.forwardmove = (forward[0] * 127.).round() as i8;
            cmd.rightmove = (right[0] * 127.).round() as i8;
            if jump {
                cmd.buttons |= buttons::JUMP;
            }
            // Short checks while crossing lanes. Leave enough time between
            // checks to come fully out of ADS, even without a contact.
            if ready
                && !jump
                && me.ammo_clip > 1
                && (t + self.salt % 36) % 36 < 21
                && self.patrol.stalled < 9
            {
                scope = true;
                self.note = "check";
            }
            if me.ammo_clip <= 1 && me.ammo_stock > 0 && t >= self.rest {
                cmd.buttons |= buttons::RELOAD;
            }
        }
        if self.tower == Tower::Watch {
            cmd.forwardmove = 0;
            cmd.rightmove = 0;
            if recent.is_none() {
                pitch = 25.;
                let sector = [180., 105., 30., -45., -120., -45., 30., 105.]
                    [((t - self.tower_time) / 10 % 8) as usize];
                yaw = me.viewangles[1] + angle_subtract(sector, me.viewangles[1]).clamp(-25., 25.);
                self.note = "tower";
            }
        }
        if me.ammo_clip == 0 && me.ammo_stock > 0 {
            cmd.buttons |= buttons::RELOAD;
        }
        // Count the blend-out too. Never renew a long check until fully unscoped.
        if me.ads_fraction == 0. && !self.held {
            self.ads = 0;
        } else {
            self.ads += 1;
        }
        if scope && t >= self.rest && self.ads < 38 {
            cmd.buttons |= buttons::ADS;
            self.held = true;
        } else {
            self.held = false;
        }
        if cmd.buttons & buttons::ADS != 0 && ready && me.ads_fraction == 0. {
            self.no_scope += 1;
        } else {
            self.no_scope = 0;
        }
        self.attack = cmd.buttons & buttons::ATTACK != 0;
        if self.attack {
            self.rest = t + 6;
        }
        self.previous_height = me.view_height;
        self.damage = me.damage_event;
        cmd.angles = encode_viewangles([pitch.clamp(-80., 80.), yaw, 0.], me.delta_angles);
        cmd
    }
}
