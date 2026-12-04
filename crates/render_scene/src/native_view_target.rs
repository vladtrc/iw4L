use bevy_ecs::prelude::Component;
use gpu_core::view_target::NativeViewTarget;
use std::ops::Deref;

/// Temporary extraction boundary. The GPU allocation and view state live in
/// gpu_core; the renderer's camera entity only retains the frame-local handle.
#[derive(Component)]
pub struct FrameViewTarget(pub NativeViewTarget);

impl Deref for FrameViewTarget {
    type Target = NativeViewTarget;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
