use bevy_ecs::prelude::Resource;
pub use runtime_contracts::clock::Time as TimeValue;
pub use runtime_contracts::clock::{ClockRuntime, Fixed, Real, Timer, TimerMode, Virtual};
pub type Time<T = ()> = crate::FrameValue<TimeValue<T>>;

impl Time<Fixed> {
    pub fn from_hz(hz: f64) -> Self {
        Self::wrap(TimeValue::<Fixed>::from_hz(hz))
    }
}

#[derive(Resource, Clone, Copy, Debug, Default)]
pub enum TimeUpdateStrategy {
    #[default]
    Automatic,
    ManualDuration(std::time::Duration),
}

impl From<TimeUpdateStrategy> for runtime_contracts::clock::TimeUpdateStrategy {
    fn from(strategy: TimeUpdateStrategy) -> Self {
        match strategy {
            TimeUpdateStrategy::Automatic => Self::Automatic,
            TimeUpdateStrategy::ManualDuration(delta) => Self::ManualDuration(delta),
        }
    }
}

pub mod prelude {
    pub use super::{Fixed, Real, Time, Timer, TimerMode, Virtual};
}
