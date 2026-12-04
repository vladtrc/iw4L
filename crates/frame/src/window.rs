use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
pub use runtime_contracts::window::*;

#[derive(Message)]
pub struct WindowFocused {
    pub focused: bool,
}

#[derive(Message)]
pub struct CursorEntered;

#[derive(Default)]
pub struct WindowPlugin {
    pub primary_window: Option<Window>,
}

impl Plugin for WindowPlugin {
    fn build(&self, app: &mut App) {
        crate::input::register(app);
        app.add_message::<WindowFocused>()
            .add_message::<CursorEntered>();
        if let Some(window) = self.primary_window.clone() {
            app.insert_resource(WindowRuntime::primary(window));
        }
    }
}
