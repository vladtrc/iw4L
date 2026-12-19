use asset_world::{ExpFog, SunFog};

pub struct FogDvars {
    pub enabled: bool,
    pub zfar: f32,
}
impl Default for FogDvars {
    fn default() -> Self {
        Self {
            enabled: true,
            zfar: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MapFrameFog {
    pub fog: ExpFog,
    previous: ExpFog,
    start_ms: i32,
    duration_ms: i32,
}
impl MapFrameFog {
    pub fn new(fog: ExpFog) -> Self {
        Self {
            fog,
            previous: fog,
            start_ms: 0,
            duration_ms: 0,
        }
    }

    pub fn set(&mut self, fog: ExpFog, time_ms: i32) {
        let current = self.sample(time_ms);
        self.previous = current;
        self.start_ms = time_ms;

        self.duration_ms = if current.density() == 0.0 {
            0
        } else {
            (fog.transition_time * 1000.0).round() as i32
        };
        self.fog = fog;
    }

    pub fn sample(&self, time_ms: i32) -> ExpFog {
        let sampled = sim::ScriptFog {
            from: fog_params(self.previous),
            to: fog_params(self.fog),
            start_ms: self.start_ms,
            duration_ms: self.duration_ms,
        }
        .sample(time_ms);
        let mut result = exp_fog(sampled);
        result.transition_time = self.fog.transition_time;
        result.volumetric = self.fog.volumetric;
        result
    }
}

fn fog_params(fog: ExpFog) -> sim::ScriptFogParams {
    sim::ScriptFogParams {
        start_dist: fog.start_dist,
        halfway_dist: fog.halfway_dist,
        color_rgb: fog.color_rgb,
        max_opacity: fog.max_opacity,
        sun: fog.sun.map(|sun| sim::ScriptSunFog {
            color_rgb: sun.color_rgb,
            sun_dir: sun.sun_dir,
            begin_angle_deg: sun.begin_angle_deg,
            end_angle_deg: sun.end_angle_deg,
            scale: sun.scale,
        }),
    }
}

fn exp_fog(fog: sim::ScriptFogParams) -> ExpFog {
    ExpFog {
        start_dist: fog.start_dist,
        halfway_dist: fog.halfway_dist,
        color_rgb: fog.color_rgb,
        max_opacity: fog.max_opacity,
        transition_time: 0.0,
        volumetric: None,
        sun: fog.sun.map(|sun| SunFog {
            color_rgb: sun.color_rgb,
            sun_dir: sun.sun_dir,
            begin_angle_deg: sun.begin_angle_deg,
            end_angle_deg: sun.end_angle_deg,
            scale: sun.scale,
        }),
    }
}

#[derive(Default)]
pub(crate) struct ScriptFogPresentation {
    applied: Option<sim::ScriptFog>,
    baseline: Option<MapFrameFog>,
}

pub fn sync_script_fog(frontend: &mut crate::RenderFrontendState, net: &net::NetState) {
    let Some(scene) = frontend.world_scene.as_ref() else {
        return;
    };
    if !scene.spawned {
        return;
    }
    let state = &mut frontend.script_fog_presentation;
    let map_fog = &mut frontend.map_frame_fog;
    let fog = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.objectives.fog);
    if fog == state.applied {
        return;
    }
    if let Some(fog) = fog {
        if state.applied.is_none() {
            state.baseline = *map_fog;
        }
        let mut target = MapFrameFog::new(exp_fog(fog.to));
        target.previous = exp_fog(fog.from);
        target.start_ms = fog.start_ms;
        target.duration_ms = fog.duration_ms;
        *map_fog = Some(target);
    } else if let Some(baseline) = state.baseline.take() {
        *map_fog = Some(baseline);
    } else {
        *map_fog = None;
    }
    state.applied = fog;
}
