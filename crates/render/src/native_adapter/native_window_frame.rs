use bevy_ecs::prelude::*;
use frame::window::WindowRuntime;
use render_contracts::window_frame::update_window_frame;
use render_gpu::NativeFrameState;

pub fn extract_native_window(main: &World, frame: &mut NativeFrameState) {
    update_window_frame(
        &mut frame.window,
        main.get_resource::<WindowRuntime>()
            .map(|runtime| &runtime.value),
    );
}
