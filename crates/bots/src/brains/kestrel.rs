use playerstate_iw4::{UserCmd, buttons};
use sim::ClientId;

use crate::brain::{BotBrain, BrainContext, encode_viewangles};
use crate::controller::HostController;
use crate::query::SightSample;

#[derive(Debug)]
pub struct Kestrel {
    navigator: HostController,
    pressed: bool,
    note: &'static str,
}

impl Kestrel {
    pub fn new(seed: u64) -> Self {
        Self {
            navigator: HostController::new(seed),
            pressed: false,
            note: "search",
        }
    }
}

impl BotBrain for Kestrel {
    fn kind(&self) -> &'static str {
        "kestrel"
    }

    fn focus_target(&self) -> Option<ClientId> {
        self.navigator.focus_target()
    }

    fn on_inactive(&mut self) {
        self.navigator.on_inactive();
        self.pressed = false;
    }

    fn debug_note(&self) -> Option<&str> {
        Some(self.note)
    }

    fn think(&mut self, ctx: &mut BrainContext<'_>) -> UserCmd {
        let mut cmd = self.navigator.think(ctx);
        let state = &ctx.obs.self_state;
        cmd.buttons &= !buttons::ATTACK;
        let Some(contact) = ctx.obs.seen.first() else {
            self.pressed = false;
            self.note = "search";
            return cmd;
        };

        let mut eye = state.origin;
        eye[2] += state.view_height;
        let dx = contact.origin[0] - eye[0];
        let dy = contact.origin[1] - eye[1];
        let range = dx.hypot(dy);
        cmd.buttons &= !buttons::SPRINT;
        cmd.buttons |= buttons::ADS;
        self.note = "track";
        for height in [50.0, 60.0, 32.0, 12.0] {
            let mut point = contact.origin;
            point[2] += height;
            match ctx.world.shot_ray(eye, point, state.id) {
                Ok(SightSample::HitPlayer { client, .. }) if client == contact.id => {}
                Ok(SightSample::Clear) => {}
                Err(_) => break,
                _ => continue,
            }
            let pitch = -(point[2] - eye[2]).atan2(range).to_degrees();
            cmd.angles =
                encode_viewangles([pitch, dy.atan2(dx).to_degrees(), 0.0], state.delta_angles);
            if !self.pressed
                && state.weapon_time_ms <= ctx.dt_ms
                && state.ammo_clip > 0
                && (state.ads_fraction >= 0.9 || range < 180.0)
            {
                cmd.buttons |= buttons::ATTACK;
                self.note = "fire";
            }
            break;
        }
        self.pressed = cmd.buttons & buttons::ATTACK != 0;
        cmd
    }
}
