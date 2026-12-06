use frame::FrameState;
use frame::clock::ClockRuntime;

use crate::NetState;

pub fn apply_time_scale(frame: &FrameState, net: &NetState, clocks: &mut ClockRuntime) {
    let paused = frame.game_paused;
    match (paused, clocks.scaled.is_paused()) {
        (true, false) => clocks.scaled.pause(),
        (false, true) => clocks.scaled.unpause(),
        _ => {}
    }
    let (plan, game_ms) = if frame.role.runs_authority() {
        (
            net.authority_world
                .as_ref()
                .and_then(|world| world.0.slow_motion()),
            f64::from(net.authority_clock.time_ms)
                + clocks.fixed.overstep().as_secs_f64() * 1000.0,
        )
    } else {
        let snapshot = net
            .last_adopted
            .next()
            .or(net.last_adopted.snap.as_deref())
            .filter(|_| net.game_active.0);
        let game_ms = if net.frame_clock.started() {
            f64::from(net.frame_clock.time())
        } else {
            snapshot.map_or(0.0, |s| f64::from(s.tick.0) * f64::from(sim::MATCH_TICK_MS))
        };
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
