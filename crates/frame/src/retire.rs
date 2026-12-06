pub use runtime_contracts::retire::{Retiring as RetirementState, RetiringInFlight};
pub type Retiring = crate::FrameValue<runtime_contracts::retire::RetireRequests>;
