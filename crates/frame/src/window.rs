use bevy_app::{App, Plugin};
pub use runtime_contracts::window::*;

pub use runtime_contracts::window::WindowRuntime as WindowRuntimeValue;
pub type WindowRuntime = crate::FrameValue<WindowRuntimeValue>;

impl WindowRuntime {
    pub fn primary(window: Window) -> Self {
        Self::wrap(WindowRuntimeValue::primary(window))
    }
}

#[derive(Default)]
pub struct WindowPlugin {
    pub primary_window: Option<Window>,
}

impl Plugin for WindowPlugin {
    fn build(&self, app: &mut App) {
        crate::input::register(app);
        if let Some(window) = self.primary_window.clone() {
            app.insert_resource(WindowRuntime::primary(window));
        }
    }
}
