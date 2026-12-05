pub use runtime_contracts::window::*;

pub use runtime_contracts::window::WindowRuntime as WindowRuntimeValue;
pub type WindowRuntime = crate::FrameValue<WindowRuntimeValue>;

impl WindowRuntime {
    pub fn primary(window: Window) -> Self {
        Self::wrap(WindowRuntimeValue::primary(window))
    }
}

#[derive(Default, Clone)]
pub struct WindowPlugin {
    pub primary_window: Option<Window>,
}
