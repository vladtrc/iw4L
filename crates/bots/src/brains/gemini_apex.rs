use math_iw4::{angle_normalize_360, angle_subtract, vect_to_angles, yaw_vectors_2d};
use playerstate_iw4::{UserCmd, buttons};
use sim::{ClientId, LifeSequence};

use crate::brain::{BotBrain, BrainContext, encode_viewangles};
use crate::nav::{NavGraph, RouteStep, RouteWork, TraversalKind, find_route_resumable, roam_node};
use crate::observation::{BotObservation, Contact, WeaponAction, WeaponClass, WeaponSlot};
use crate::query::{ObstacleKind, SightSample};

/// All 17 `mp_dm_spawn` coordinates extracted from `mp_rust` (`zone_vault`).
const RUST_DM_SPAWNS: [[f32; 3]; 17] = [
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

/// Skeletal probe Z-offsets in 1-shot-kill priority order for `cheytac_fmj_mp`.
const PROBE_HEIGHTS: [f32; 5] = [52.0, 44.0, 62.0, 34.0, 14.0];

const PITCH_LIMIT: f32 = 82.0;
const ARRIVE_DIST: f32 = 48.0;
const RUST_MID_X: f32 = 600.0;
const RUST_MID_Y: f32 = 800.0;

#[derive(Clone, Debug)]
struct EnemyTrack {
    id: ClientId,
    pos: [f32; 3],
    vel: [f32; 3],
    last_seen_tick: u32,
    consecutive_seen: u32,
    last_probe_z: f32,
    last_shot_tick: Option<u32>,
    stun_tried: bool,
}

#[derive(Debug)]
pub struct GeminiApex {
    rng: u64,
    life: Option<LifeSequence>,

    // Spread, trigger & anti-hardscope tracking (strictly < 3s consecutive ADS)
    spread_est: f32,
    prev_attack: bool,
    prev_ads: bool,
    prev_melee: bool,
    prev_frag: bool,
    prev_smoke: bool,
    ads_streak_ticks: u32,
    ads_unscoped_ticks: u32,
    ads_force_unscope: bool,
    prev_sniper_clip: i32,
    stuns_left: u8,
    knives_left: u8,

    // Damage reflex
    last_damage_event: u32,
    damage_snap_yaw: Option<f32>,
    damage_snap_until: u32,

    // Target memory & spawn prediction
    enemy: Option<EnemyTrack>,
    last_enemy_area: Option<[f32; 3]>,
    committed_spawn_idx: Option<usize>,
    committed_goal: Option<[f32; 3]>,
    goal_commit_tick: u32,
    recent_spawns: [Option<usize>; 6],
    recent_spawn_cursor: usize,
    quadrant_visit_tick: [u32; 4],

    // Dynamic elevated power spots discovered once from NavGraph
    power_spots_ready: bool,
    power_spots: Vec<[f32; 3]>,
    power_spot_cursor: usize,
    goals_since_power: u32,

    // Smooth crosshair placement (no jarring spin-botting)
    look_target_yaw: Option<f32>,
    look_probe_tick: u32,
    last_yaw: Option<f32>,

    // Navigation
    route_work: RouteWork,
    route: Vec<RouteStep>,
    route_idx: usize,
    route_goal: Option<[f32; 3]>,
    route_plan_tick: u32,
    last_pos: [f32; 3],
    stuck_ticks: u32,

    // Combat movement
    strafe_dir: f32,
    strafe_next_flip: u32,

    // Telemetry state tag
    note: &'static str,
}

impl GeminiApex {
    pub fn new(seed: u64) -> Self {
        let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xF135_7AEA_2E62_A9C5;
        if rng == 0 {
            rng = 1;
        }
        Self {
            rng,
            life: None,
            spread_est: 0.0,
            prev_attack: false,
            prev_ads: false,
            prev_melee: false,
            prev_frag: false,
            prev_smoke: false,
            ads_streak_ticks: 0,
            ads_unscoped_ticks: 10,
            ads_force_unscope: false,
            prev_sniper_clip: 5,
            stuns_left: 2,
            knives_left: 1,
            last_damage_event: 0,
            damage_snap_yaw: None,
            damage_snap_until: 0,
            enemy: None,
            last_enemy_area: None,
            committed_spawn_idx: None,
            committed_goal: None,
            goal_commit_tick: 0,
            recent_spawns: [None; 6],
            recent_spawn_cursor: 0,
            quadrant_visit_tick: [0; 4],
            power_spots_ready: false,
            power_spots: Vec::new(),
            power_spot_cursor: 0,
            goals_since_power: 0,
            look_target_yaw: None,
            look_probe_tick: 0,
            last_yaw: None,
            route_work: RouteWork::default(),
            route: Vec::new(),
            route_idx: 0,
            route_goal: None,
            route_plan_tick: 0,
            last_pos: [0.0; 3],
            stuck_ticks: 0,
            strafe_dir: if seed & 1 == 0 { 1.0 } else { -1.0 },
            strafe_next_flip: 0,
            note: "init",
        }
    }

    fn next_u32(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        (x >> 32) as u32
    }

    fn reset_life(&mut self, obs: &BotObservation) {
        self.life = Some(obs.self_state.life_sequence);
        self.spread_est = 0.0;
        self.prev_attack = false;
        self.prev_ads = false;
        self.prev_melee = false;
        self.prev_frag = false;
        self.prev_smoke = false;
        self.ads_streak_ticks = 0;
        self.ads_unscoped_ticks = 10;
        self.ads_force_unscope = false;
        self.prev_sniper_clip = obs.self_state.ammo_clip;
        self.stuns_left = 2;
        self.knives_left = 1;
        self.last_damage_event = obs.self_state.damage_event;
        self.damage_snap_yaw = None;
        self.damage_snap_until = 0;
        self.committed_spawn_idx = None;
        self.committed_goal = None;
        self.goal_commit_tick = 0;
        self.recent_spawns = [None; 6];
        self.route.clear();
        self.route_idx = 0;
        self.route_goal = None;
        self.route_plan_tick = 0;
        self.last_pos = obs.self_state.origin;
        self.stuck_ticks = 0;
        self.strafe_dir = if self.next_u32() & 1 == 0 { 1.0 } else { -1.0 };
        self.strafe_next_flip = obs.tick + 4;
        self.look_target_yaw = None;
        self.look_probe_tick = 0;
        self.last_yaw = None;
        self.note = "spawn";
    }

    /// Discover top 4 spatially separated elevated high-ground nodes from `NavGraph` once per match.
    fn init_power_spots(&mut self, nav: &NavGraph) {
        if self.power_spots_ready || nav.nodes.is_empty() {
            return;
        }
        self.power_spots_ready = true;
        // Rank nodes by elevation Z (high-ground platforms/ramps on mp_rust) + degree (well-connected).
        let mut ranked: Vec<(usize, f32)> = nav
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, p)| {
                // Keep within central playable arena with decent connectivity
                nav.adj[*i].len() >= 3
                    && p[0] > -200.0
                    && p[0] < 1450.0
                    && p[1] > 0.0
                    && p[1] < 1600.0
            })
            .map(|(i, p)| {
                let center_dist = dist2_xy(*p, [RUST_MID_X, RUST_MID_Y, p[2]]);
                let score = p[2] - center_dist * 0.08;
                (i, score)
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

        for (idx, _) in ranked {
            let p = nav.nodes[idx];
            if self.power_spots.iter().all(|&q| dist2_xy(p, q) >= 280.0) {
                self.power_spots.push(p);
                if self.power_spots.len() >= 4 {
                    break;
                }
            }
        }
    }

    fn update_spread_estimate(&mut self, obs: &BotObservation, dt_s: f32) {
        let s = &obs.self_state;
        let is_sniper = s.weapon_class == WeaponClass::Sniper;
        let move_add = if is_sniper { 5.0 } else { 4.5 };
        let decay_rate = if is_sniper { 5.0 } else { 4.0 };
        let ground_decay_mult = if s.on_ground { 1.0 } else { 0.5 };

        if s.ads_fraction >= 0.999 {
            let decay = decay_rate * dt_s * 255.0 * ground_decay_mult;
            self.spread_est = (self.spread_est - decay).max(0.0);
        } else {
            let speed_xy = (s.velocity[0] * s.velocity[0] + s.velocity[1] * s.velocity[1]).sqrt();
            let mut inc = 0.0_f32;
            if speed_xy > 11.0 {
                inc += move_add * (speed_xy / 190.0).min(1.5) * dt_s * 255.0;
            }
            if !s.on_ground {
                inc += 2.56 * dt_s * 255.0;
            }
            let decay = decay_rate * dt_s * 255.0 * ground_decay_mult;
            self.spread_est = (self.spread_est + inc - decay).clamp(0.0, 255.0);
        }
    }

    fn find_weapons(obs: &BotObservation) -> (Option<WeaponSlot>, Option<WeaponSlot>) {
        let sniper = obs
            .inventory
            .iter()
            .copied()
            .find(|w| w.facts.selectable && w.class == WeaponClass::Sniper);
        let magnum =
            obs.inventory.iter().copied().find(|w| {
                w.facts.selectable && w.class != WeaponClass::Sniper && w.facts.quick_select
            });
        (sniper, magnum)
    }

    fn update_enemy_track(&mut self, obs: &BotObservation, dt_s: f32) -> Option<Contact> {
        let best = obs.seen.iter().copied().min_by(|a, b| {
            let da = dist3_sq(obs.self_state.origin, a.origin);
            let db = dist3_sq(obs.self_state.origin, b.origin);
            da.total_cmp(&db)
        });

        if let Some(contact) = best {
            match &mut self.enemy {
                Some(track) if track.id == contact.id => {
                    let tick_gap = obs.tick.saturating_sub(track.last_seen_tick);
                    if tick_gap == 1 {
                        let raw_vel = [
                            (contact.origin[0] - track.pos[0]) / dt_s,
                            (contact.origin[1] - track.pos[1]) / dt_s,
                            (contact.origin[2] - track.pos[2]) / dt_s,
                        ];
                        if (raw_vel[0] * raw_vel[0] + raw_vel[1] * raw_vel[1]).sqrt() < 600.0 {
                            track.vel = [
                                track.vel[0] * 0.25 + raw_vel[0] * 0.75,
                                track.vel[1] * 0.25 + raw_vel[1] * 0.75,
                                track.vel[2] * 0.25 + raw_vel[2] * 0.75,
                            ];
                            track.consecutive_seen = track.consecutive_seen.saturating_add(1);
                        } else {
                            track.vel = [0.0; 3];
                            track.consecutive_seen = 1;
                            track.last_shot_tick = None;
                        }
                    } else {
                        track.vel = [0.0; 3];
                        track.consecutive_seen = 1;
                    }
                    track.pos = contact.origin;
                    track.last_seen_tick = obs.tick;
                    track.stun_tried = false;
                }
                _ => {
                    self.enemy = Some(EnemyTrack {
                        id: contact.id,
                        pos: contact.origin,
                        vel: [0.0; 3],
                        last_seen_tick: obs.tick,
                        consecutive_seen: 1,
                        last_probe_z: 52.0,
                        last_shot_tick: None,
                        stun_tried: false,
                    });
                }
            }
            self.last_enemy_area = Some(contact.physical_origin);
            Some(contact)
        } else {
            None
        }
    }

    /// Probes centerline heights + lateral shoulder offsets (`±9u`) + wall-safe velocity lead verification.
    fn probe_target_aim_point(
        &mut self,
        ctx: &mut BrainContext<'_>,
        contact: Contact,
        eye_for_lead_check: [f32; 3],
    ) -> ([f32; 3], bool, bool) {
        let eye = ctx.obs.eye();
        let self_id = ctx.obs.self_state.id;

        let mut hit_pt: Option<[f32; 3]> = None;
        let mut fmj_pt: Option<[f32; 3]> = None;

        for &h in &PROBE_HEIGHTS {
            let pt = [contact.origin[0], contact.origin[1], contact.origin[2] + h];
            match ctx.world.shot_ray(eye, pt, self_id) {
                Ok(SightSample::HitPlayer { client, .. }) if client == contact.id => {
                    hit_pt = Some(pt);
                    break;
                }
                Ok(SightSample::Blocked {
                    obstacle: ObstacleKind::Glass,
                    ..
                }) => {
                    if fmj_pt.is_none() {
                        fmj_pt = Some(pt);
                    }
                }
                Ok(_) => continue,
                Err(_) => break,
            }
        }

        // Lateral shoulder probes (±9u perpendicular to view) to catch corner-peekers!
        if hit_pt.is_none() {
            let dx = contact.origin[0] - eye[0];
            let dy = contact.origin[1] - eye[1];
            let len = (dx * dx + dy * dy).sqrt().max(1.0);
            let rx = -dy / len * 9.0;
            let ry = dx / len * 9.0;
            'lateral: for &h in &[50.0_f32, 36.0] {
                for &sign in &[1.0_f32, -1.0] {
                    let pt = [
                        contact.origin[0] + rx * sign,
                        contact.origin[1] + ry * sign,
                        contact.origin[2] + h,
                    ];
                    match ctx.world.shot_ray(eye, pt, self_id) {
                        Ok(SightSample::HitPlayer { client, .. }) if client == contact.id => {
                            hit_pt = Some(pt);
                            break 'lateral;
                        }
                        Ok(_) => continue,
                        Err(_) => break 'lateral,
                    }
                }
            }
        }

        if hit_pt.is_none() && fmj_pt.is_none() {
            let pt = [
                contact.origin[0],
                contact.origin[1],
                contact.origin[2] + 48.0,
            ];
            if let Ok(SightSample::Clear | SightSample::HitPlayer { .. }) =
                ctx.world.sight_ray(eye, pt, self_id)
            {
                fmj_pt = Some(pt);
            }
        }

        let (base_pt, direct_hit, fmj_ok) = if let Some(pt) = hit_pt {
            if let Some(track) = &mut self.enemy {
                track.last_probe_z = pt[2] - contact.origin[2];
            }
            (pt, true, false)
        } else if let Some(pt) = fmj_pt {
            (pt, false, true)
        } else {
            let fallback_z = self.enemy.as_ref().map_or(48.0, |t| t.last_probe_z);
            (
                [
                    contact.origin[0],
                    contact.origin[1],
                    contact.origin[2] + fallback_z,
                ],
                false,
                false,
            )
        };

        // Wall-safe 1-tick velocity lead: never lead into a solid wall corner!
        let dt_s = (ctx.dt_ms as f32) * 0.001;
        let final_pt = if let Some(track) = &self.enemy {
            if track.consecutive_seen >= 2
                && (track.vel[0] * track.vel[0] + track.vel[1] * track.vel[1]) > 400.0
            {
                let led = [
                    base_pt[0] + track.vel[0] * dt_s * 0.85,
                    base_pt[1] + track.vel[1] * dt_s * 0.85,
                    base_pt[2] + track.vel[2] * dt_s * 0.5,
                ];
                match ctx.world.sight_ray(eye_for_lead_check, led, self_id) {
                    Ok(SightSample::Blocked { .. }) => base_pt,
                    _ => led,
                }
            } else {
                base_pt
            }
        } else {
            base_pt
        };

        (final_pt, direct_hit, fmj_ok)
    }

    /// Natural crosshair placement: keeps view smoothly aimed down open lanes
    /// toward the expected threat or upcoming corner without jarring spin sweeps.
    fn natural_patrol_yaw(
        &mut self,
        ctx: &mut BrainContext<'_>,
        goal_yaw: f32,
        move_yaw: f32,
    ) -> f32 {
        let tick = ctx.obs.tick;
        let eye = ctx.obs.eye();
        let self_id = ctx.obs.self_state.id;

        if self.look_target_yaw.is_none() || tick.saturating_sub(self.look_probe_tick) >= 6 {
            self.look_probe_tick = tick;

            let is_open = |ctx: &mut BrainContext<'_>, yaw: f32, dist: f32| -> bool {
                let (fwd, _) = yaw_vectors_2d(yaw);
                let end = [eye[0] + fwd[0] * dist, eye[1] + fwd[1] * dist, eye[2]];
                !matches!(
                    ctx.world.sight_ray(eye, end, self_id),
                    Ok(SightSample::Blocked { .. })
                )
            };

            let goal_in_front = angle_subtract(goal_yaw, move_yaw).abs() <= 105.0;
            let chosen = if goal_in_front && is_open(ctx, goal_yaw, 240.0) {
                goal_yaw
            } else if is_open(ctx, move_yaw, 220.0) {
                move_yaw
            } else {
                // Pre-aim the open side of an upcoming corner, preferring the side closer to goal_yaw.
                let prefer_left = angle_subtract(goal_yaw, move_yaw) >= 0.0;
                let offsets = if prefer_left {
                    [35.0_f32, -35.0, 70.0, -70.0]
                } else {
                    [-35.0_f32, 35.0, -70.0, 70.0]
                };
                offsets
                    .into_iter()
                    .map(|off| angle_normalize_360(move_yaw + off))
                    .find(|&y| is_open(ctx, y, 220.0))
                    .unwrap_or(move_yaw)
            };

            self.look_target_yaw = Some(angle_normalize_360(chosen));
        }

        let target = self.look_target_yaw.unwrap_or(move_yaw);
        self.step_yaw_toward(target, 16.0)
    }

    fn step_yaw_toward(&self, target_yaw: f32, max_deg_per_tick: f32) -> f32 {
        let Some(prev) = self.last_yaw else {
            return angle_normalize_360(target_yaw);
        };
        let delta = angle_subtract(target_yaw, prev);
        let step = delta.clamp(-max_deg_per_tick, max_deg_per_tick);
        angle_normalize_360(prev + step)
    }

    fn record_visited_spawn(&mut self, idx: usize) {
        self.recent_spawns[self.recent_spawn_cursor] = Some(idx);
        self.recent_spawn_cursor = (self.recent_spawn_cursor + 1) % self.recent_spawns.len();
    }

    fn pick_committed_spawn_goal(
        &mut self,
        ctx: &mut BrainContext<'_>,
        force_new: bool,
    ) -> [f32; 3] {
        let my_pos = ctx.obs.self_state.origin;
        let tick = ctx.obs.tick;

        let cur_q = rust_quadrant(my_pos);
        self.quadrant_visit_tick[cur_q] = tick;

        if !force_new {
            if let Some(goal) = self.committed_goal {
                let arrived = dist2_xy(my_pos, goal) < 120.0;
                let expired = tick.saturating_sub(self.goal_commit_tick) >= 280;
                if !arrived && !expired && self.stuck_ticks < 12 {
                    return goal;
                }
                if arrived {
                    if let Some(idx) = self.committed_spawn_idx {
                        self.record_visited_spawn(idx);
                    }
                }
            }
        }

        // Every 3rd hunt cycle (when not right after a kill), visit a high-ground power spot!
        self.goals_since_power = self.goals_since_power.saturating_add(1);
        if !force_new && self.goals_since_power >= 3 && !self.power_spots.is_empty() {
            self.goals_since_power = 0;
            let spot = self.power_spots[self.power_spot_cursor % self.power_spots.len()];
            self.power_spot_cursor = self.power_spot_cursor.wrapping_add(1);
            if dist2_xy(my_pos, spot) > 180.0 {
                self.committed_spawn_idx = None;
                self.committed_goal = Some(spot);
                self.goal_commit_tick = tick;
                self.route.clear();
                self.route_idx = 0;
                return spot;
            }
        }

        let my_eye = ctx.obs.eye();
        let self_id = ctx.obs.self_state.id;

        let mut candidates: Vec<(usize, f32)> = RUST_DM_SPAWNS
            .iter()
            .enumerate()
            .map(|(i, &sp)| {
                let d = dist3(my_pos, sp);
                let well = (1600.0 - (d - 1600.0).abs()) / 1600.0;
                let bad = if d < 1200.0 {
                    (1200.0 - d) / 1200.0
                } else {
                    0.0
                };
                let mut score = well - 2.0 * bad;

                let q = rust_quadrant(sp);
                let stale_ticks = tick.saturating_sub(self.quadrant_visit_tick[q]) as f32;
                score += (stale_ticks / 250.0).min(1.6);

                if let Some(last) = self.last_enemy_area {
                    if dist3(last, sp) < 350.0 {
                        score -= 1.5;
                    }
                }
                if self.recent_spawns.contains(&Some(i)) {
                    score -= 1.8;
                }
                if self.committed_spawn_idx == Some(i) {
                    score -= 2.5;
                }
                if d < 250.0 {
                    score -= 3.0;
                }
                (i, score)
            })
            .collect();
        candidates.sort_by(|a, b| b.1.total_cmp(&a.1));

        let mut chosen = candidates[0].0;
        for &(idx, _) in candidates.iter().take(4) {
            let sp = RUST_DM_SPAWNS[idx];
            let probe = [sp[0], sp[1], sp[2] + 48.0];
            match ctx.world.sight_ray(my_eye, probe, self_id) {
                Ok(SightSample::Blocked { .. }) => {
                    chosen = idx;
                    break;
                }
                Ok(_) => continue,
                Err(_) => {
                    chosen = idx;
                    break;
                }
            }
        }

        let goal = RUST_DM_SPAWNS[chosen];
        self.committed_spawn_idx = Some(chosen);
        self.committed_goal = Some(goal);
        self.goal_commit_tick = tick;
        self.route.clear();
        self.route_idx = 0;
        goal
    }

    fn follow_nav(&mut self, ctx: &mut BrainContext<'_>, goal: [f32; 3]) -> ([f32; 2], bool) {
        let pos = ctx.obs.self_state.origin;
        let tick = ctx.obs.tick;

        if dist2_xy(pos, self.last_pos) < 4.5 {
            self.stuck_ticks = self.stuck_ticks.saturating_add(1);
        } else {
            self.stuck_ticks = 0;
        }
        self.last_pos = pos;

        let need_replan = self.route.is_empty()
            || self.route_idx >= self.route.len()
            || self.stuck_ticks >= 12
            || self.route_goal.is_none_or(|g| {
                dist3(g, goal) > 128.0 && tick.saturating_sub(self.route_plan_tick) >= 12
            });

        if need_replan {
            if let Some(nav) = ctx.nav {
                let effective_goal = if self.stuck_ticks >= 12 {
                    self.stuck_ticks = 0;
                    let salt = self.next_u32() ^ tick;
                    roam_node(nav, pos, salt).unwrap_or(goal)
                } else {
                    goal
                };
                match find_route_resumable(
                    &mut ctx.world,
                    nav,
                    pos,
                    effective_goal,
                    None,
                    ctx.astar_budget,
                    &mut self.route_work,
                ) {
                    Ok(steps) if !steps.is_empty() => {
                        self.route = steps;
                        self.route_idx = 0;
                        self.route_goal = Some(effective_goal);
                        self.route_plan_tick = tick;
                    }
                    _ => {}
                }
            }
        }

        while self.route_idx < self.route.len() {
            let wp = self.route[self.route_idx].position;
            if dist2_xy(pos, wp) < ARRIVE_DIST && (pos[2] - wp[2]).abs() < 64.0 {
                self.route_idx += 1;
            } else {
                break;
            }
        }

        if let Some(step) = self.route.get(self.route_idx) {
            let target = step.position;
            let break_glass = step.kind == TraversalKind::BreakGlass;
            ([target[0] - pos[0], target[1] - pos[1]], break_glass)
        } else {
            ([goal[0] - pos[0], goal[1] - pos[1]], false)
        }
    }
}

impl BotBrain for GeminiApex {
    fn kind(&self) -> &'static str {
        "gemini_apex"
    }

    fn focus_target(&self) -> Option<ClientId> {
        self.enemy.as_ref().map(|e| e.id)
    }

    fn on_inactive(&mut self) {
        self.route.clear();
        self.route_idx = 0;
        self.route_goal = None;
        self.committed_goal = None;
        self.prev_attack = false;
        self.prev_ads = false;
        self.prev_melee = false;
        self.prev_frag = false;
        self.prev_smoke = false;
        self.ads_streak_ticks = 0;
        self.ads_unscoped_ticks = 10;
        self.ads_force_unscope = false;
        self.note = "inactive";
    }

    fn debug_note(&self) -> Option<&str> {
        Some(self.note)
    }

    fn think(&mut self, ctx: &mut BrainContext<'_>) -> UserCmd {
        if !self.power_spots_ready {
            if let Some(nav) = ctx.nav {
                self.init_power_spots(nav);
            }
        }

        let obs = ctx.obs;
        let s = &obs.self_state;
        let dt_s = (ctx.dt_ms as f32) * 0.001;

        if self.life != Some(s.life_sequence) {
            self.reset_life(obs);
        }

        self.update_spread_estimate(obs, dt_s);

        // Enforce anti-hardscope rule: never stay in ADS >= 3.0s (60 ticks).
        // Unscoping sniper takes 12 ticks (0.6s), so triggering force-unscope at 32 ticks
        // guarantees total consecutive ADS time stays <= 44 ticks (2.2s).
        if s.ads_fraction > 0.001 || self.prev_ads {
            self.ads_streak_ticks = self.ads_streak_ticks.saturating_add(1);
            self.ads_unscoped_ticks = 0;
        } else {
            self.ads_streak_ticks = 0;
            self.ads_unscoped_ticks = self.ads_unscoped_ticks.saturating_add(1);
        }
        if self.ads_streak_ticks >= 32 {
            self.ads_force_unscope = true;
        } else if self.ads_force_unscope && self.ads_unscoped_ticks >= 2 {
            self.ads_force_unscope = false;
        }
        let ads_allowed = !self.ads_force_unscope;

        if s.weapon_class == WeaponClass::Sniper && s.ammo_clip < self.prev_sniper_clip {
            if s.ads_fraction < 0.999 {
                self.spread_est = 255.0;
            }
        }
        if s.weapon_class == WeaponClass::Sniper {
            self.prev_sniper_clip = s.ammo_clip;
        }

        if s.damage_event != self.last_damage_event {
            self.last_damage_event = s.damage_event;
            if s.damage_yaw != 255 || s.damage_pitch != 255 {
                let travel_yaw = s.damage_yaw as f32 * (360.0 / 256.0);
                let attacker_yaw = angle_normalize_360(travel_yaw + 180.0);
                self.damage_snap_yaw = Some(attacker_yaw);
                self.damage_snap_until = obs.tick.saturating_add(6);
            }
        }

        let (sniper_slot, magnum_slot) = Self::find_weapons(obs);
        let on_sniper = s.weapon_class == WeaponClass::Sniper;
        let mut desired_weapon = s.weapon;
        let mut buttons: u32 = 0;
        let mut melee_yaw: f32 = 0.0;
        let mut melee_dist: u8 = 0;

        let seen_contact = self.update_enemy_track(obs, dt_s);

        let my_eye_brake = [
            s.origin[0] + s.velocity[0] * 0.036,
            s.origin[1] + s.velocity[1] * 0.036,
            s.origin[2] + s.view_height + s.velocity[2] * 0.025,
        ];
        let my_eye_cur = obs.eye();

        let (desired_angles, wish_xy) = if let Some(contact) = seen_contact {
            // === COMBAT MODE ===
            self.damage_snap_yaw = None;
            self.committed_goal = None;
            let dist = dist3(s.origin, contact.origin);

            let (aim_pt, direct_hit, fmj_ok) =
                self.probe_target_aim_point(ctx, contact, my_eye_brake);

            if obs.tick >= self.strafe_next_flip {
                self.strafe_dir = -self.strafe_dir;
                self.strafe_next_flip = obs.tick + 3 + (self.next_u32() % 5);
            }
            let to_enemy = [
                contact.origin[0] - s.origin[0],
                contact.origin[1] - s.origin[1],
            ];
            let perp = [
                -to_enemy[1] * self.strafe_dir,
                to_enemy[0] * self.strafe_dir,
            ];

            let sniper_rechambering =
                on_sniper && s.weapon_action == WeaponAction::Busy && s.weapon_time_ms > 520;
            let sniper_dropping = on_sniper && s.weapon_action == WeaponAction::Dropping;
            let sniper_empty = on_sniper && s.ammo_clip == 0;

            let want_magnum = magnum_slot.is_some_and(|m| m.clip > 0)
                && (sniper_empty || sniper_dropping || (sniper_rechambering && dist < 500.0));

            let can_melee = s.on_ground
                && !self.prev_melee
                && dist <= 115.0
                && (!on_sniper || s.ads_fraction <= 0.01)
                && matches!(s.weapon_action, WeaponAction::Ready | WeaponAction::Firing);

            let can_throw_knife = s.on_ground
                && !self.prev_frag
                && self.knives_left > 0
                && dist < 240.0
                && direct_hit
                && on_sniper
                && (sniper_rechambering || sniper_empty);

            if can_melee && direct_hit {
                let aim_angles = aim_at(my_eye_cur, aim_pt);
                buttons |= buttons::MELEE_CHARGE;
                melee_yaw = aim_angles[1];
                melee_dist = dist.clamp(1.0, 128.0).round() as u8;
                self.note = "melee:lunge";
                (aim_angles, to_enemy)
            } else if can_throw_knife {
                let aim_angles = aim_at(my_eye_brake, aim_pt);
                buttons |= buttons::FRAG;
                self.knives_left -= 1;
                self.note = "knife:throw";
                let knife_angles = [aim_angles[0] - (dist * 0.004).min(4.0), aim_angles[1], 0.0];
                (knife_angles, [0.0, 0.0])
            } else if want_magnum && on_sniper {
                if let Some(m) = magnum_slot {
                    desired_weapon = m.weapon;
                }
                buttons |= buttons::CROUCH;
                self.note = "magnum:switch";
                (aim_at(my_eye_cur, aim_pt), perp)
            } else if on_sniper {
                // Quickscope discipline: unscope during bolt rechamber (>300ms left) and respect hardscope cap.
                let rechamber_unscope =
                    s.weapon_action == WeaponAction::Busy && s.weapon_time_ms > 300;
                let can_quickscope = ads_allowed && !rechamber_unscope;

                if can_quickscope {
                    buttons |= buttons::ADS;
                }

                let ads_ready_this_tick = s.ads_fraction >= 0.999;
                let spread_ready = self.spread_est <= 15.0;
                let weapon_ready =
                    matches!(s.weapon_action, WeaponAction::Ready | WeaponAction::Firing)
                        && s.weapon_time_ms <= 50
                        && s.ammo_clip > 0
                        && !self.prev_attack;

                if weapon_ready
                    && ads_ready_this_tick
                    && spread_ready
                    && (direct_hit || fmj_ok)
                    && s.on_ground
                    && can_quickscope
                {
                    buttons |= buttons::ATTACK;
                    // Force a clean full unscope after every sniper shot (true quickscope).
                    self.ads_force_unscope = true;
                    if let Some(track) = &mut self.enemy {
                        track.last_shot_tick = Some(obs.tick);
                    }
                    self.note = if direct_hit {
                        "sniper:fire"
                    } else {
                        "sniper:fmj_fire"
                    };
                    (aim_at(my_eye_brake, aim_pt), [0.0, 0.0])
                } else {
                    let wish = if !weapon_ready {
                        // Unscoped crouch-bob during rechamber to dodge counter-shots
                        if s.weapon_action == WeaponAction::Busy
                            && s.weapon_time_ms > 150
                            && (obs.tick / 4) % 2 == 0
                        {
                            buttons |= buttons::CROUCH;
                        }
                        self.note = "sniper:rechamber";
                        if dist < 240.0 {
                            [perp[0] - to_enemy[0] * 0.4, perp[1] - to_enemy[1] * 0.4]
                        } else {
                            perp
                        }
                    } else if !ads_allowed {
                        self.note = "sniper:unscope";
                        perp
                    } else if !ads_ready_this_tick {
                        // Quickscope: crouch-brake near full ADS so spread decays fast
                        if s.ads_fraction >= 0.5 {
                            buttons |= buttons::CROUCH;
                        }
                        self.note = "sniper:quickscope";
                        if s.ads_fraction >= 0.625 {
                            [0.0, 0.0]
                        } else {
                            perp
                        }
                    } else if !spread_ready {
                        self.note = "sniper:wait_spread";
                        [0.0, 0.0]
                    } else {
                        self.note = "sniper:hold";
                        perp
                    };
                    (aim_at(my_eye_cur, aim_pt), wish)
                }
            } else {
                // === .44 MAGNUM CQB SHREDDER ===
                // Hipfire is accurate <= 350u (2 deg cone); only ADS beyond 350u when allowed.
                if dist > 350.0 && ads_allowed {
                    buttons |= buttons::ADS;
                }
                let weapon_ready =
                    matches!(s.weapon_action, WeaponAction::Ready | WeaponAction::Firing)
                        && s.weapon_time_ms <= 50
                        && s.ammo_clip > 0
                        && !self.prev_attack;

                // Fire IMMEDIATELY at <= 350u (2 deg hip cone!), or after 150ms ADS beyond 350u!
                let accuracy_ok = dist <= 350.0 || s.ads_fraction >= 0.66;
                if weapon_ready && accuracy_ok && (direct_hit || fmj_ok) {
                    buttons |= buttons::ATTACK;
                    self.note = "magnum:fire";
                    (aim_at(my_eye_brake, aim_pt), perp)
                } else {
                    self.note = "magnum:track";
                    let wish = if dist < 180.0 {
                        [to_enemy[0] + perp[0] * 0.5, to_enemy[1] + perp[1] * 0.5]
                    } else {
                        perp
                    };
                    (aim_at(my_eye_cur, aim_pt), wish)
                }
            }
        } else {
            // === HUNT / STUN / HIGH-GROUND / SPAWN-PREDICTION MODE ===
            let ticks_since_seen = self
                .enemy
                .as_ref()
                .map_or(999, |e| obs.tick.saturating_sub(e.last_seen_tick));

            let likely_just_killed = self.enemy.as_ref().is_some_and(|e| {
                e.last_shot_tick
                    .is_some_and(|st| e.last_seen_tick.saturating_sub(st) <= 2)
            });

            // Bank Stun Grenade when enemy ducks behind cover (3..=7 ticks ago, 180..=700u)
            let mut did_special_action: Option<([f32; 3], [f32; 2])> = None;
            if !likely_just_killed
                && (3..=7).contains(&ticks_since_seen)
                && self.stuns_left > 0
                && !self.prev_smoke
                && s.on_ground
                && s.weapon_action == WeaponAction::Ready
            {
                if let Some(track) = &mut self.enemy {
                    if !track.stun_tried {
                        let d = dist3(s.origin, track.pos);
                        if (180.0..=700.0).contains(&d) {
                            track.stun_tried = true;
                            self.stuns_left -= 1;
                            buttons |= buttons::SMOKE;
                            let mut ang = aim_at(
                                my_eye_cur,
                                [track.pos[0], track.pos[1], track.pos[2] + 32.0],
                            );
                            ang[0] = (ang[0] - (d * 0.022).clamp(4.0, 18.0)).clamp(-60.0, 45.0);
                            self.note = "stun:throw";
                            did_special_action = Some((ang, [0.0, 0.0]));
                        }
                    }
                }
            }

            if let Some((ang, wish)) = did_special_action {
                (ang, wish)
            } else {
                if !on_sniper && ticks_since_seen >= 20 {
                    if let Some(sn) = sniper_slot {
                        if sn.clip > 0 || sn.stock > 0 {
                            desired_weapon = sn.weapon;
                        }
                    }
                }

                let active_slot = obs.inventory.iter().find(|w| w.weapon == s.weapon);
                let safe_to_reload =
                    (likely_just_killed && ticks_since_seen <= 12) || ticks_since_seen >= 20;
                let want_reload = safe_to_reload
                    && s.weapon_action == WeaponAction::Ready
                    && active_slot.is_some_and(|w| {
                        let threshold = if on_sniper { 2 } else { 3 };
                        w.clip <= threshold && w.clip < w.facts.clip_size && w.stock > 0
                    });

                let post_kill_sprint =
                    likely_just_killed && (2..=18).contains(&ticks_since_seen) && !want_reload;

                let recently_seen_alive = self.enemy.as_ref().is_some_and(|e| {
                    let age = obs.tick.saturating_sub(e.last_seen_tick);
                    age < 70 && !likely_just_killed && dist3(s.origin, e.pos) > 100.0
                });

                let (goal, mode_note) = if recently_seen_alive {
                    (self.enemy.as_ref().unwrap().pos, "hunt:lastseen")
                } else {
                    let g = self.pick_committed_spawn_goal(
                        ctx,
                        likely_just_killed && ticks_since_seen <= 2,
                    );
                    let tag = if self.committed_spawn_idx.is_none() {
                        "hunt:power"
                    } else {
                        "hunt:spawn"
                    };
                    (g, tag)
                };

                let (wish_xy, break_glass) = self.follow_nav(ctx, goal);

                let goal_yaw = aim_at(my_eye_cur, [goal[0], goal[1], goal[2] + 48.0])[1];
                let move_yaw = if wish_xy[0] * wish_xy[0] + wish_xy[1] * wish_xy[1] > 1.0 {
                    angle_normalize_360(wish_xy[1].atan2(wish_xy[0]).to_degrees())
                } else {
                    goal_yaw
                };

                let desired_angles = if let Some(snap_yaw) = self.damage_snap_yaw {
                    if obs.tick <= self.damage_snap_until {
                        self.note = "damage:snap";
                        [0.0, snap_yaw, 0.0]
                    } else {
                        self.damage_snap_yaw = None;
                        self.note = mode_note;
                        let yaw = self.natural_patrol_yaw(ctx, goal_yaw, move_yaw);
                        [-2.0, yaw, 0.0]
                    }
                } else if post_kill_sprint {
                    buttons |= buttons::SPRINT;
                    self.note = "hunt:sprint";
                    [-2.0, self.step_yaw_toward(move_yaw, 20.0), 0.0]
                } else {
                    let yaw = self.natural_patrol_yaw(ctx, goal_yaw, move_yaw);
                    self.note = if want_reload { "reload" } else { mode_note };
                    [-2.0, yaw, 0.0]
                };

                if want_reload {
                    buttons |= buttons::RELOAD;
                } else if break_glass && !self.prev_melee && !post_kill_sprint {
                    buttons |= buttons::MELEE_CHARGE;
                }

                (desired_angles, wish_xy)
            }
        };

        let clamped_angles = [
            desired_angles[0].clamp(-PITCH_LIMIT, PITCH_LIMIT),
            angle_normalize_360(desired_angles[1]),
            0.0,
        ];
        self.last_yaw = Some(clamped_angles[1]);
        let (forwardmove, rightmove) = wish_to_move(clamped_angles[1], wish_xy);

        self.prev_attack = (buttons & buttons::ATTACK) != 0;
        self.prev_ads = (buttons & buttons::ADS) != 0;
        self.prev_melee = (buttons & buttons::MELEE_CHARGE) != 0;
        self.prev_frag = (buttons & buttons::FRAG) != 0;
        self.prev_smoke = (buttons & buttons::SMOKE) != 0;

        UserCmd {
            angles: encode_viewangles(clamped_angles, s.delta_angles),
            buttons,
            weapon: desired_weapon,
            weapon_mapped: desired_weapon,
            forwardmove,
            rightmove,
            melee_charge_yaw: melee_yaw,
            melee_charge_dist: melee_dist,
            ..UserCmd::default()
        }
    }
}

fn rust_quadrant(p: [f32; 3]) -> usize {
    let east = usize::from(p[0] >= RUST_MID_X);
    let north = usize::from(p[1] >= RUST_MID_Y);
    (north << 1) | east
}

fn aim_at(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let delta = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    let mut angles = vect_to_angles(delta);
    angles[0] = angle_subtract(angles[0], 0.0);
    angles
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

fn dist3(a: [f32; 3], b: [f32; 3]) -> f32 {
    dist3_sq(a, b).sqrt()
}

fn dist3_sq(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    let dz = a[2] - b[2];
    dx * dx + dy * dy + dz * dz
}

fn dist2_xy(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dx = a[0] - b[0];
    let dy = a[1] - b[1];
    (dx * dx + dy * dy).sqrt()
}
