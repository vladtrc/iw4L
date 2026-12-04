use bevy_app::{App, PreUpdate};
use bevy_ecs::prelude::*;
pub use runtime_contracts::input::*;

#[derive(SystemSet, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct NativeInputStage;

pub(crate) fn register(app: &mut App) {
    app.init_resource::<InputFrame>()
        .init_resource::<crate::controller::Gamepads>()
        .init_resource::<crate::controller::RumbleQueue>()
        .add_message::<KeyboardInput>()
        .add_message::<FocusLost>()
        .add_message::<MouseButtonInput>()
        .add_message::<MouseMotion>()
        .add_message::<MouseWheel>()
        .add_systems(PreUpdate, prepare_input.in_set(NativeInputStage));
}

fn prepare_input(
    mut input: ResMut<InputFrame>,
    mut keyboard: MessageReader<KeyboardInput>,
    mut focus: MessageReader<FocusLost>,
    mut buttons: MessageReader<MouseButtonInput>,
    mut motion: MessageReader<MouseMotion>,
) {
    input.begin_frame();
    for event in keyboard.read() {
        input.keyboard(event);
    }
    for event in buttons.read() {
        input.mouse_button(*event);
    }
    for event in motion.read() {
        input.mouse_motion(*event);
    }
    if focus.read().next().is_some() {
        input.focus_lost();
    }
    focus.clear();
}
