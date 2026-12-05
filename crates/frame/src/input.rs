use bevy_app::App;
use bevy_ecs::prelude::*;
pub use runtime_contracts::input::*;

pub use runtime_contracts::input::{
    InputFrame as InputFrameValue, KeyboardInput as KeyboardInputValue,
    MouseButtonInput as MouseButtonInputValue, MouseMotion as MouseMotionValue,
    MouseWheel as MouseWheelValue,
};
pub type InputFrame = crate::FrameValue<InputFrameValue>;
pub type InputEvents = crate::FrameValue<runtime_contracts::input::InputEvents>;
pub type KeyResetRequest = crate::FrameValue<runtime_contracts::input::KeyResetRequest>;

pub(crate) fn register(app: &mut App) {
    app.init_resource::<InputFrame>()
        .init_resource::<InputEvents>()
        .init_resource::<KeyResetRequest>()
        .init_resource::<crate::controller::Gamepads>()
        .init_resource::<crate::controller::RumbleQueue>();
}

pub fn publish_input(world: &mut World, runtime: &mut InputRuntime) {
    if !world.contains_resource::<InputFrame>() {
        return;
    }
    if std::mem::take(&mut world.resource_mut::<KeyResetRequest>().value.0) {
        runtime.reset_physical_keys();
    }
    let next = runtime.advance(&mut world.resource_mut::<InputEvents>().value);
    world.resource_mut::<InputFrame>().value = next.clone();
}
