pub use runtime_contracts::input::*;

pub use runtime_contracts::input::{
    InputFrame as InputFrameValue, KeyboardInput as KeyboardInputValue,
    MouseButtonInput as MouseButtonInputValue, MouseMotion as MouseMotionValue,
    MouseWheel as MouseWheelValue,
};
pub type InputFrame = crate::FrameValue<InputFrameValue>;
pub type InputEvents = crate::FrameValue<runtime_contracts::input::InputEvents>;
pub type KeyResetRequest = crate::FrameValue<runtime_contracts::input::KeyResetRequest>;

pub fn publish_input(frame: &mut crate::FrameState, runtime: &mut InputRuntime) {
    if std::mem::take(&mut frame.key_reset.value.0) {
        runtime.reset_physical_keys();
    }
    let next = runtime.advance(&mut frame.input_events.value);
    frame.input_frame.value = next.clone();
}
