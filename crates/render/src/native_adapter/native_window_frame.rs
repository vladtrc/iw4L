use frame::FrameState;
use render_contracts::window_frame::update_window_frame;
use render_gpu::NativeFrameState;

pub fn extract_native_window(frame: &FrameState, state: &mut NativeFrameState) {
    update_window_frame(
        &mut state.window,
        frame.window.as_ref().map(|runtime| &runtime.value),
    );
}
