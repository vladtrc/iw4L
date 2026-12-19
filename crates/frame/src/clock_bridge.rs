//! Native clock stepping over FrameState.
use crate::FrameState;
use crate::clock::ClockRuntime;

/// Capture the initial clock configuration after startup. From here on the
/// native host owns elapsed time and fixed-step accumulation.
pub fn take_clock_runtime(frame: &FrameState) -> ClockRuntime {
    ClockRuntime {
        real: frame.time_real,
        scaled: frame.time_virtual,
        fixed: frame.time_fixed,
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
    clocks.begin_frame(frame.time_strategy, std::time::Instant::now());
    frame.time_real = clocks.real;
    frame.time_virtual = clocks.scaled;
    frame.time = clocks.scaled.sample();
}
