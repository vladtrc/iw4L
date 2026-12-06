//! Native clock stepping over FrameState.
use crate::FrameState;
use crate::clock::ClockRuntime;

/// Capture the initial clock configuration after startup. From here on the
/// native host owns elapsed time and fixed-step accumulation.
pub fn take_clock_runtime(frame: &FrameState) -> ClockRuntime {
    ClockRuntime {
        real: frame.time_real.value,
        scaled: frame.time_virtual.value,
        fixed: frame.time_fixed.value,
    }
}

pub fn update_frame_clocks(frame: &mut FrameState, clocks: &mut ClockRuntime) {
    clocks
        .scaled
        .set_relative_speed(frame.time_virtual.relative_speed());
    if frame.time_virtual.is_paused() {
        clocks.scaled.pause();
    } else {
        clocks.scaled.unpause();
    }
    clocks.begin_frame(frame.time_strategy.into(), std::time::Instant::now());
    frame.time_real.value = clocks.real;
    frame.time_virtual.value = clocks.scaled;
    frame.time.value = clocks.scaled.sample();
}

pub fn run_fixed_steps(
    frame: &mut FrameState,
    clocks: &mut ClockRuntime,
    mut step: impl FnMut(&mut FrameState),
) {
    clocks.begin_fixed_steps();
    while clocks.next_fixed_step() {
        frame.time_fixed.value = clocks.fixed;
        frame.time.value = clocks.fixed.sample();
        step(frame);
        frame.messages_ready = true;
    }
    frame.time_fixed.value = clocks.fixed;
    frame.time.value = clocks.scaled.sample();
}
