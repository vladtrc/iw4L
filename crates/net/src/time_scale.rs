use bevy_ecs::prelude::*;
use frame::clock::ClockRuntime;
use frame::RuntimeRole;

use crate::client::runtime::LastAdoptedSnapshot;
use crate::{AuthorityClock, AuthorityWorld, FrameClock, GameActive};

pub fn apply_time_scale(world: &World, clocks: &mut ClockRuntime) {
    let Some(role) = world.get_resource::<RuntimeRole>() else {
        return;
    };
    let paused = world.contains_resource::<frame::GamePaused>();
    match (paused, clocks.scaled.is_paused()) {
        (true, false) => clocks.scaled.pause(),
        (false, true) => clocks.scaled.unpause(),
        _ => {}
    }
    let authority = world.get_resource::<AuthorityWorld>();
    let authority_clock = world.get_resource::<AuthorityClock>();
    let adopted = world.get_resource::<LastAdoptedSnapshot>();
    let clock = world.get_resource::<FrameClock>();
    let active = world.get_resource::<GameActive>();
    let (plan, game_ms) = if role.runs_authority() {
        (
            authority.as_ref().and_then(|world| world.0.slow_motion()),
            authority_clock
                .as_ref()
                .map_or(0.0, |clock| f64::from(clock.time_ms))
                + clocks.fixed.overstep().as_secs_f64() * 1000.0,
        )
    } else {
        let snapshot = adopted
            .as_ref()
            .and_then(|a| a.next().or(a.snap.as_deref()))
            .filter(|_| active.as_ref().is_none_or(|active| active.0));
        let game_ms = clock.as_ref().filter(|clock| clock.started()).map_or_else(
            || snapshot.map_or(0.0, |s| f64::from(s.tick.0) * f64::from(sim::MATCH_TICK_MS)),
            |clock| f64::from(clock.time()),
        );
        (
            snapshot.and_then(|s| s.meta.objectives.slow_motion),
            game_ms,
        )
    };
    clocks.scaled.set_relative_speed(
        plan.filter(|p| p.valid())
            .map_or(1.0, |p| p.sample(game_ms)),
    );
}
