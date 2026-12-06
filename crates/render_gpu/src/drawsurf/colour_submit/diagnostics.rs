use crate::diag::render_frame_diag::{ColourFrameCounters, ColourPreparationCounters};

#[derive(Default)]
pub(in crate::drawsurf) struct ExactColourSubmitCensus {
    pub(super) preparation: SubmitPreparationCensus,
    pub(super) frame: ExactColourFrameCensus,
    pub(in crate::drawsurf) submitted_keys: Vec<u64>,
    pub(in crate::drawsurf) world_exec_ready_keys: Vec<u64>,
}

impl ExactColourSubmitCensus {
    pub(super) fn begin_prepare(&mut self, recording: bool) {
        self.submitted_keys.clear();
        if recording {
            self.frame = ExactColourFrameCensus::default();
        }
    }

    pub(super) fn publish_coverage(&mut self, submitted: &[u64], world_ready: &[u64]) {
        self.submitted_keys.clear();
        self.submitted_keys.extend_from_slice(submitted);
        self.world_exec_ready_keys.clear();
        self.world_exec_ready_keys.extend_from_slice(world_ready);
    }
}

#[derive(Default)]
pub(super) struct SubmitPreparationCensus {
    pub(super) counters: ColourPreparationCounters,
    pub(super) ready_draws: u32,
    pub(super) refused_draws: u32,
    pub(super) log_frame: u32,
    pub(super) set_bind_group0_n: Option<u32>,
    pub(super) set_bind_group1_n: Option<u32>,
    pub(super) material_runs_n: Option<u32>,
    pub(super) pass_setups_n: Option<u32>,
    pub(super) obj_binds_n: Option<u32>,
    pub(super) shell_hits_n: Option<u32>,
    pub(super) shell_misses_n: Option<u32>,
    pub(super) overlay_const_writes_n: Option<u32>,
    pub(super) overlay_need_known_n: Option<u32>,
}

#[derive(Default)]
pub(super) struct ExactColourFrameCensus {
    pub(super) counters: ColourFrameCounters,
    pub(super) set_state_n: Option<u32>,
    pub(super) multi_draw_n: Option<u32>,
    pub(super) multi_draw_commands_n: Option<u32>,
}

pub(super) fn copy_submit_prepare_ms(
    census: &ExactColourSubmitCensus,
    slot: Option<&crate::diag::render_frame_diag::SharedRenderStagesSlot>,
) {
    if !perf::recording() {
        return;
    }

    for (counter, value) in [
        (
            perf::counter!("dip_colour", "iw4l.render", handle),
            census.preparation.counters.gpu_ready,
        ),
        (
            perf::counter!("dip_sun", "iw4l.render", handle),
            census.frame.counters.sun_shadow_gpu,
        ),
        (
            perf::counter!("bind0", "iw4l.render", handle),
            census.preparation.set_bind_group0_n,
        ),
        (
            perf::counter!("bind1", "iw4l.render", handle),
            census.preparation.set_bind_group1_n,
        ),
        (
            perf::counter!("cmd_state", "iw4l.render", handle),
            census.frame.set_state_n,
        ),
        (
            perf::counter!("overlay_const_writes", "iw4l.render", handle),
            census.preparation.overlay_const_writes_n,
        ),
        (
            perf::counter!("multi_draw", "iw4l.render", handle),
            census.frame.multi_draw_n,
        ),
        (
            perf::counter!("multi_draw_cmds", "iw4l.render", handle),
            census.frame.multi_draw_commands_n,
        ),
    ] {
        if let Some(value) = value {
            counter.emit(f64::from(value));
        }
    }
    for (counter, value) in [
        (
            perf::counter!("submit_sun", "iw4l.render", handle),
            census.frame.counters.sun_shadow_submit_ms,
        ),
        (
            perf::counter!("submit_gather", "iw4l.render", handle),
            census.frame.counters.submit_gather_ms,
        ),
        (
            perf::counter!("submit_prepare", "iw4l.render", handle),
            census.frame.counters.submit_prepare_ms,
        ),
        (
            perf::counter!("submit_arena", "iw4l.render", handle),
            census.frame.counters.submit_arena_ms,
        ),
        (
            perf::counter!("submit_record", "iw4l.render", handle),
            census.frame.counters.submit_record_ms,
        ),
    ] {
        if let Some(value) = value {
            counter.emit(f64::from(value));
        }
    }
    let Some(slot) = slot else {
        return;
    };
    if let Ok(mut guard) = slot.0.lock() {
        guard.colour_frame = census.frame.counters.clone();
        guard.colour_preparation = census.preparation.counters.clone();
    }
}
