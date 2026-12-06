use std::collections::HashMap;

use playerstate_iw4::{UserCmd, buttons};
use sim::ClientId;
use sim::match_state::ClientMatchState;

use crate::observation::{BotEvent, BotObservation, Stance, WeaponAction, WeaponClass};

#[derive(Default)]
struct PrevBotState {
    life_sequence: Option<sim::LifeSequence>,
    damage_event: u32,
    weapon: u16,
    ammo_clip: i32,
    kills: i32,
    deaths: i32,
}

/// Emits structured per-tick and combat-event Perfetto instant events
/// (`bot_tick`, `bot_event`, `arena_summary`) under `"iw4l.sim"` whenever
/// `perf::recording()` (`IW4L_PERF=1`) is active. Zero overhead otherwise.
#[derive(Default)]
pub struct ArenaTelemetry {
    prev: HashMap<u32, PrevBotState>,
}

impl ArenaTelemetry {
    pub fn is_active(&self) -> bool {
        perf::recording()
    }

    pub fn reset(&mut self) {
        self.prev.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_tick(
        &mut self,
        tick: u32,
        time_ms: i32,
        client_id: ClientId,
        name: &str,
        brain: &str,
        obs: &BotObservation,
        cmd: &UserCmd,
        score_row: Option<&ClientMatchState>,
        think_us: u64,
        traces_used: u32,
        astar_used: u32,
        note: Option<&str>,
    ) {
        if !perf::recording() {
            return;
        }
        let s = &obs.self_state;
        let seen_count = obs.seen.len() as u32;
        let seen_dist_raw = obs
            .seen
            .iter()
            .map(|c| {
                let dx = c.origin[0] - s.origin[0];
                let dy = c.origin[1] - s.origin[1];
                let dz = c.origin[2] - s.origin[2];
                (dx * dx + dy * dy + dz * dz).sqrt()
            })
            .fold(f32::INFINITY, f32::min);
        let seen_dist = seen_dist_raw.is_finite().then_some(seen_dist_raw);
        let stance = match s.stance {
            Stance::Stand => "Stand",
            Stance::Crouch => "Crouch",
            Stance::Prone => "Prone",
        };
        let weapon_class = match s.weapon_class {
            WeaponClass::Assault => "Assault",
            WeaponClass::Smg => "Smg",
            WeaponClass::Lmg => "Lmg",
            WeaponClass::Sniper => "Sniper",
            WeaponClass::Shotgun => "Shotgun",
        };
        let weapon_action = match s.weapon_action {
            WeaponAction::Ready => "Ready",
            WeaponAction::Raising => "Raising",
            WeaponAction::Dropping => "Dropping",
            WeaponAction::Firing => "Firing",
            WeaponAction::Reloading => "Reloading",
            WeaponAction::Busy => "Busy",
        };
        let b = cmd.buttons;
        let bit = |mask: u32| u32::from((b & mask) != 0);

        perf::instant!("bot_tick", "iw4l.sim", |ctx| {
            ctx.arg("tick", tick);
            ctx.arg("time_ms", time_ms);
            ctx.arg("client_id", client_id.0);
            ctx.arg("name", name);
            ctx.arg("brain", brain);
            ctx.arg("life", s.life_sequence.0);
            ctx.arg("x", s.origin[0]);
            ctx.arg("y", s.origin[1]);
            ctx.arg("z", s.origin[2]);
            ctx.arg("vx", s.velocity[0]);
            ctx.arg("vy", s.velocity[1]);
            ctx.arg("vz", s.velocity[2]);
            ctx.arg("pitch", s.viewangles[0]);
            ctx.arg("yaw", s.viewangles[1]);
            ctx.arg("health", s.health);
            ctx.arg("stance", stance);
            ctx.arg("weapon", u32::from(s.weapon));
            ctx.arg("weapon_class", weapon_class);
            ctx.arg("weapon_action", weapon_action);
            ctx.arg("ads", s.ads_fraction);
            ctx.arg("ammo_clip", s.ammo_clip);
            ctx.arg("ammo_stock", s.ammo_stock);
            ctx.arg("seen_count", seen_count);
            ctx.arg("seen_dist", seen_dist);
            ctx.arg("attack", bit(buttons::ATTACK));
            ctx.arg("ads_btn", bit(buttons::ADS));
            ctx.arg("jump", bit(buttons::JUMP));
            ctx.arg("crouch", bit(buttons::CROUCH));
            ctx.arg("sprint", bit(buttons::SPRINT));
            ctx.arg("melee", bit(buttons::MELEE_CHARGE));
            ctx.arg("reload", bit(buttons::RELOAD));
            ctx.arg("fwd", i32::from(cmd.forwardmove));
            ctx.arg("right", i32::from(cmd.rightmove));
            ctx.arg("think_us", think_us);
            ctx.arg("traces_used", traces_used);
            ctx.arg("astar_used", astar_used);
            ctx.arg("damage_event", s.damage_event);
            ctx.arg("damage_count", s.damage_count);
            ctx.arg("note", note);
        });

        let prev = self.prev.entry(client_id.0).or_default();
        if prev.life_sequence != Some(s.life_sequence) {
            let detail = format!(
                "pos=({:.0},{:.0},{:.0})",
                s.origin[0], s.origin[1], s.origin[2]
            );
            emit_event(
                tick,
                time_ms,
                client_id.0,
                name,
                brain,
                "spawn",
                None,
                s.life_sequence.0 as i32,
                &detail,
                None,
            );
            prev.life_sequence = Some(s.life_sequence);
            prev.damage_event = s.damage_event;
            prev.weapon = s.weapon;
            prev.ammo_clip = s.ammo_clip;
        } else {
            if s.weapon == prev.weapon && s.ammo_clip < prev.ammo_clip {
                let fired = prev.ammo_clip - s.ammo_clip;
                let detail = match seen_dist {
                    Some(d) => format!(
                        "weapon={} ads={:.2} seen={seen_count} dist={d:.1}",
                        s.weapon, s.ads_fraction
                    ),
                    None => format!(
                        "weapon={} ads={:.2} seen={seen_count}",
                        s.weapon, s.ads_fraction
                    ),
                };
                emit_event(
                    tick,
                    time_ms,
                    client_id.0,
                    name,
                    brain,
                    "shot",
                    None,
                    fired,
                    &detail,
                    Some(s.ads_fraction),
                );
            }
            if s.damage_event != prev.damage_event {
                let detail = format!(
                    "yaw={} pitch={} hp={}",
                    s.damage_yaw, s.damage_pitch, s.health
                );
                emit_event(
                    tick,
                    time_ms,
                    client_id.0,
                    name,
                    brain,
                    "damaged",
                    None,
                    s.damage_count,
                    &detail,
                    None,
                );
            }
            prev.damage_event = s.damage_event;
            prev.weapon = s.weapon;
            prev.ammo_clip = s.ammo_clip;
        }

        for event in &obs.events {
            match *event {
                BotEvent::Spotted { id } => emit_event(
                    tick,
                    time_ms,
                    client_id.0,
                    name,
                    brain,
                    "spotted",
                    Some(id.0),
                    1,
                    "",
                    None,
                ),
                BotEvent::LostSight { id } => emit_event(
                    tick,
                    time_ms,
                    client_id.0,
                    name,
                    brain,
                    "lost_sight",
                    Some(id.0),
                    0,
                    "",
                    None,
                ),
            }
        }

        if let Some(row) = score_row {
            emit_score_deltas(prev, tick, time_ms, client_id.0, name, brain, row);
        }
    }

    pub fn record_scoreboard_delta(
        &mut self,
        tick: u32,
        time_ms: i32,
        client_id: ClientId,
        name: &str,
        brain: &str,
        row: &ClientMatchState,
    ) {
        if !perf::recording() {
            return;
        }
        let prev = self.prev.entry(client_id.0).or_default();
        emit_score_deltas(prev, tick, time_ms, client_id.0, name, brain, row);
    }

    pub fn record_summary_json(&mut self, summary_json: &str) {
        if !perf::recording() {
            return;
        }
        perf::instant!("arena_summary", "iw4l.sim", |ctx| {
            ctx.arg("data", summary_json);
        });
    }
}

fn emit_score_deltas(
    prev: &mut PrevBotState,
    tick: u32,
    time_ms: i32,
    client_id: u32,
    name: &str,
    brain: &str,
    row: &ClientMatchState,
) {
    if row.kills > prev.kills {
        let detail = format!("score={}", row.score);
        emit_event(
            tick, time_ms, client_id, name, brain, "kill", None, row.kills, &detail, None,
        );
    }
    if row.deaths > prev.deaths {
        let detail = format!("score={}", row.score);
        emit_event(
            tick, time_ms, client_id, name, brain, "death", None, row.deaths, &detail, None,
        );
    }
    prev.kills = row.kills;
    prev.deaths = row.deaths;
}

#[allow(clippy::too_many_arguments)]
fn emit_event(
    tick: u32,
    time_ms: i32,
    client_id: u32,
    name: &str,
    brain: &str,
    kind: &str,
    other_id: Option<u32>,
    value: i32,
    detail: &str,
    ads: Option<f32>,
) {
    perf::instant!("bot_event", "iw4l.sim", |ctx| {
        ctx.arg("tick", tick);
        ctx.arg("time_ms", time_ms);
        ctx.arg("client_id", client_id);
        ctx.arg("name", name);
        ctx.arg("brain", brain);
        ctx.arg("kind", kind);
        ctx.arg("other_id", other_id);
        ctx.arg("value", value);
        ctx.arg("detail", detail);
        ctx.arg("ads", ads);
    });
}
