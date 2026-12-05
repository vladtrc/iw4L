//! Legacy schedule boundary for independent native clock values.
use crate::clock::{ClockRuntime, Fixed, Real, Time, TimeUpdateStrategy, Virtual};
use bevy_app::prelude::*;
use bevy_ecs::{
    message::{MessageRegistry, ShouldUpdateMessages},
    prelude::*,
    schedule::ScheduleLabel,
};

#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BeforeFixedSteps;

#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AfterFixedSteps;

pub struct NativeClockPlugin;
impl Plugin for NativeClockPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Time>()
            .init_resource::<Time<Real>>()
            .init_resource::<Time<Virtual>>()
            .init_resource::<Time<Fixed>>()
            .init_resource::<TimeUpdateStrategy>()
            .init_schedule(BeforeFixedSteps)
            .init_schedule(AfterFixedSteps);
        app.world_mut()
            .resource_mut::<MessageRegistry>()
            .should_update = ShouldUpdateMessages::Waiting;
    }
}

/// Capture the initial clock configuration after startup registration. From
/// here on the native host owns elapsed time and fixed-step accumulation.
pub fn take_clock_runtime(world: &World) -> ClockRuntime {
    ClockRuntime {
        real: world.resource::<Time<Real>>().value,
        scaled: world.resource::<Time<Virtual>>().value,
        fixed: world.resource::<Time<Fixed>>().value,
    }
}

pub fn update_frame_clocks(world: &mut World, clocks: &mut ClockRuntime) {
    // The existing controls may change speed/pause at the tail of a frame.
    // Only these controls are read back; elapsed time remains host-owned.
    let control = world.resource::<Time<Virtual>>();
    clocks.scaled.set_relative_speed(control.relative_speed());
    if control.is_paused() {
        clocks.scaled.pause();
    } else {
        clocks.scaled.unpause();
    }
    clocks.begin_frame(
        (*world.resource::<TimeUpdateStrategy>()).into(),
        std::time::Instant::now(),
    );
    world.resource_mut::<Time<Real>>().value = clocks.real;
    world.resource_mut::<Time<Virtual>>().value = clocks.scaled;
    world.resource_mut::<Time>().value = clocks.scaled.sample();
}

pub fn run_fixed_steps(world: &mut World, clocks: &mut ClockRuntime) {
    clocks.begin_fixed_steps();
    while clocks.next_fixed_step() {
        world.resource_mut::<Time<Fixed>>().value = clocks.fixed;
        world.resource_mut::<Time>().value = clocks.fixed.sample();
        let _ = world.try_run_schedule(FixedFirst);
        let _ = world.try_run_schedule(FixedPreUpdate);
        let _ = world.try_run_schedule(FixedUpdate);
        let _ = world.try_run_schedule(FixedPostUpdate);
        if let Some(mut registry) = world.get_resource_mut::<MessageRegistry>() {
            registry.should_update = ShouldUpdateMessages::Ready;
        }
        let _ = world.try_run_schedule(FixedLast);
    }
    world.resource_mut::<Time<Fixed>>().value = clocks.fixed;
    world.resource_mut::<Time>().value = clocks.scaled.sample();
}
