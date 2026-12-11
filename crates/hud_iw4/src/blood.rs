pub const MSEC_TO_SEC: f32 = 0.001;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CampaignPainVision {
    enabled: bool,
    intensity: f32,
}

impl CampaignPainVision {
    pub fn update(
        &mut self,
        requested: bool,
        frametime_ms: i32,
        in_rate: f32,
        out_rate: f32,
    ) -> f32 {
        if requested {
            self.enabled = true;
        }
        if !self.enabled {
            return self.intensity;
        }
        let dt = frametime_ms as f32 * MSEC_TO_SEC;
        if requested {
            self.intensity = if in_rate <= 0.0 {
                1.0
            } else {
                (self.intensity + in_rate * dt).min(1.0)
            };
        } else if out_rate <= 0.0 {
            *self = Self::default();
        } else {
            self.intensity -= out_rate * dt;
            if self.intensity < 0.0 {
                *self = Self::default();
            }
        }
        self.intensity
    }
}

pub const HUD_BLOOD_OVERLAY_LERP_RATE_DEFAULT: f32 = 0.3;

pub const HEALTH_FRAC_PM_TYPE_NONE: i32 = 8;

const BLOOD_OVERLAY_HIDDEN_PM_TYPES: [i32; 6] = [2, 3, 5, 6, 8, 9];

pub fn get_health_fraction(health: i32, max_health: i32, pm_type: i32) -> f32 {
    if health == 0 || max_health == 0 || pm_type == HEALTH_FRAC_PM_TYPE_NONE {
        return 0.0;
    }
    let raw = health as f32 / max_health as f32;
    raw.clamp(0.0, 1.0)
}

pub fn blood_overlay_lerp(
    mut intensity: f32,
    health_frac: f32,
    frametime_ms: i32,
    lerp_rate: f32,
) -> f32 {
    let target = 1.0 - health_frac;
    if target < intensity {
        if lerp_rate <= 0.0 {
            intensity = target;
        } else {
            intensity -= frametime_ms as f32 * MSEC_TO_SEC * lerp_rate;
        }
    }
    if intensity < target {
        intensity = target;
    }
    intensity
}

pub fn should_draw_blood_overlay(
    blood_enabled: bool,
    should_draw_hud: bool,
    in_killcam_hud_gate: bool,
    pm_type: i32,
) -> bool {
    if !blood_enabled || !should_draw_hud || in_killcam_hud_gate {
        return false;
    }
    !BLOOD_OVERLAY_HIDDEN_PM_TYPES.contains(&pm_type)
}
