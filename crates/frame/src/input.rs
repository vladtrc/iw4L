use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::{message::MessageCursor, schedule::ScheduleLabel};
pub use runtime_contracts::input::*;

pub use runtime_contracts::input::{
    InputFrame as InputFrameValue, KeyboardInput as KeyboardInputValue,
    MouseButtonInput as MouseButtonInputValue, MouseMotion as MouseMotionValue, MouseWheel as MouseWheelValue,
};
pub type InputFrame = crate::FrameValue<InputFrameValue>;
pub type KeyboardInput = crate::FrameMessage<KeyboardInputValue>;
pub type MouseButtonInput = crate::FrameMessage<MouseButtonInputValue>;
pub type MouseMotion = crate::FrameMessage<MouseMotionValue>;
pub type MouseWheel = crate::FrameMessage<MouseWheelValue>;

#[derive(Message, Clone, Copy, Debug)]
pub struct FocusLost;

#[derive(ScheduleLabel, Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub struct BeforeNativeInput;

pub(crate) fn register(app: &mut App) {
    app.init_resource::<InputFrame>()
        .init_resource::<crate::controller::Gamepads>()
        .init_resource::<crate::controller::RumbleQueue>()
        .add_message::<KeyboardInput>()
        .add_message::<FocusLost>()
        .add_message::<MouseButtonInput>()
        .add_message::<MouseMotion>()
        .add_message::<MouseWheel>()
        .init_schedule(BeforeNativeInput);
}

#[derive(Default)]
pub struct InputRuntime {
    frame: InputFrameValue,
    keyboard: MessageCursor<KeyboardInput>,
    focus: MessageCursor<FocusLost>,
    buttons: MessageCursor<MouseButtonInput>,
    motion: MessageCursor<MouseMotion>,
}

impl InputRuntime {
    pub fn publish(&mut self, world: &mut World) {
        let Some(previous) = world.get_resource::<InputFrame>() else {
            return;
        };
        // Legacy input capture can reset keyboard state after publication.
        self.frame.keys = previous.keys.clone();
        self.frame.begin_frame();
        for event in self
            .keyboard
            .read(world.resource::<Messages<KeyboardInput>>())
        {
            self.frame.keyboard(event);
        }
        for event in self
            .buttons
            .read(world.resource::<Messages<MouseButtonInput>>())
        {
            self.frame.mouse_button(event.value);
        }
        for event in self.motion.read(world.resource::<Messages<MouseMotion>>()) {
            self.frame.mouse_motion(event.value);
        }
        let focus = world.resource::<Messages<FocusLost>>();
        if self.focus.read(focus).next().is_some() {
            self.frame.focus_lost();
        }
        self.focus.clear(focus);
        world.resource_mut::<InputFrame>().value = self.frame.clone();
    }
}
