//! Native monotonic, scaled and fixed-step clocks. The caller owns all clock
//! state and decides when to run each step.
use std::time::{Duration, Instant};

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug)]
pub struct Time<T: Send + Sync + 'static = ()> {
    elapsed: Duration,
    delta: Duration,
    context: T,
}

impl<T: Default + Send + Sync + 'static> Default for Time<T> {
    fn default() -> Self {
        Self {
            elapsed: Duration::ZERO,
            delta: Duration::ZERO,
            context: T::default(),
        }
    }
}

impl<T: Send + Sync + 'static> Time<T> {
    pub fn delta(&self) -> Duration {
        self.delta
    }
    pub fn delta_secs(&self) -> f32 {
        self.delta.as_secs_f32()
    }
    pub fn delta_secs_f64(&self) -> f64 {
        self.delta.as_secs_f64()
    }
    pub fn elapsed_secs_f64(&self) -> f64 {
        self.elapsed.as_secs_f64()
    }
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }
    pub fn elapsed_secs(&self) -> f32 {
        self.elapsed.as_secs_f32()
    }
    pub fn advance_by(&mut self, delta: Duration) {
        self.delta = delta;
        self.elapsed += delta;
    }
    pub fn sample(&self) -> Time {
        Time {
            elapsed: self.elapsed,
            delta: self.delta,
            context: (),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Real {
    origin: Instant,
    previous: Option<Instant>,
}
impl Default for Real {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            previous: None,
        }
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, Default)]
pub enum TimeUpdateStrategy {
    #[default]
    Automatic,
    ManualDuration(Duration),
}

impl Time<Real> {
    pub fn update(&mut self, strategy: TimeUpdateStrategy, now: Instant) {
        let delta = match (self.context.previous, strategy) {
            (None, _) => Duration::ZERO,
            (Some(previous), TimeUpdateStrategy::Automatic) => {
                now.saturating_duration_since(previous)
            }
            (Some(_), TimeUpdateStrategy::ManualDuration(delta)) => delta,
        };
        self.context.previous = Some(match (self.context.previous, strategy) {
            (previous, TimeUpdateStrategy::ManualDuration(delta)) => {
                previous.unwrap_or(self.context.origin) + delta
            }
            _ => now,
        });
        self.advance_by(delta);
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Virtual {
    speed: f64,
    paused: bool,
}
impl Default for Virtual {
    fn default() -> Self {
        Self {
            speed: 1.0,
            paused: false,
        }
    }
}
impl Time<Virtual> {
    pub fn update(&mut self, raw: Duration) {
        let delta = if self.context.paused {
            Duration::ZERO
        } else if self.context.speed == 1.0 {
            raw
        } else {
            raw.mul_f64(self.context.speed)
        };
        self.advance_by(delta.min(Duration::from_millis(250)));
    }
    pub fn relative_speed(&self) -> f32 {
        self.context.speed as f32
    }
    pub fn set_relative_speed(&mut self, speed: f32) {
        assert!(speed.is_finite() && speed >= 0.0, "invalid clock speed");
        self.context.speed = f64::from(speed);
    }
    pub fn is_paused(&self) -> bool {
        self.context.paused
    }
    pub fn pause(&mut self) {
        self.context.paused = true;
    }
    pub fn unpause(&mut self) {
        self.context.paused = false;
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Fixed {
    step: Duration,
    pending: Duration,
}
impl Default for Fixed {
    fn default() -> Self {
        Self {
            step: Duration::from_micros(15625),
            pending: Duration::ZERO,
        }
    }
}
impl Time<Fixed> {
    pub fn from_hz(hz: f64) -> Self {
        assert!(hz.is_finite() && hz > 0.0, "invalid fixed clock frequency");
        let step = Duration::from_secs_f64(1.0 / hz);
        assert!(!step.is_zero(), "fixed clock step must be nonzero");
        Self {
            context: Fixed {
                step,
                pending: Duration::ZERO,
            },
            ..Self::default()
        }
    }
    pub fn overstep(&self) -> Duration {
        self.context.pending
    }
    pub fn timestep(&self) -> Duration {
        self.context.step
    }
    pub fn accumulate(&mut self, delta: Duration) {
        self.context.pending += delta;
    }
    pub fn next_step(&mut self) -> bool {
        if self.context.pending < self.context.step {
            return false;
        }
        self.context.pending -= self.context.step;
        self.advance_by(self.context.step);
        true
    }
}

#[derive(Clone, Copy, Debug)]
pub enum TimerMode {
    Once,
}

#[derive(Clone, Debug)]
pub struct Timer {
    remaining: Duration,
}
impl Timer {
    pub fn new(duration: Duration, _: TimerMode) -> Self {
        Self {
            remaining: duration,
        }
    }
    pub fn tick(&mut self, delta: Duration) -> &Self {
        self.remaining = self.remaining.saturating_sub(delta);
        self
    }
    pub fn is_finished(&self) -> bool {
        self.remaining.is_zero()
    }
}

pub mod prelude {
    pub use super::{Fixed, Real, Time, Timer, TimerMode, Virtual};
}

/// The host owns all elapsed-time and accumulator state. Consumers can receive
/// read-only samples without owning time progression.
#[derive(Default)]
pub struct ClockRuntime {
    pub real: Time<Real>,
    pub scaled: Time<Virtual>,
    pub fixed: Time<Fixed>,
}

impl ClockRuntime {
    pub fn begin_frame(&mut self, strategy: TimeUpdateStrategy, now: Instant) {
        self.real.update(strategy, now);
        self.scaled.update(self.real.delta());
    }

    pub fn begin_fixed_steps(&mut self) {
        self.fixed.accumulate(self.scaled.delta());
    }
    pub fn next_fixed_step(&mut self) -> bool {
        self.fixed.next_step()
    }
}
