pub use runtime_contracts::controller::Gamepads as GamepadsValue;
pub use runtime_contracts::controller::*;
pub type Gamepads = crate::FrameValue<GamepadsValue>;
pub type RumbleQueue = crate::FrameValue<runtime_contracts::controller::RumbleQueue>;
