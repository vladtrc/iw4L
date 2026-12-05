use gpu_core::view_target::NativeViewTarget;
use std::{ops::Deref, sync::Arc};

/// Temporary extraction boundary. The GPU allocation and view state live in
/// gpu_core; the renderer's camera entity only retains the frame-local handle.
#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Component))]
#[derive(Clone)]
pub struct FrameViewTarget(pub Arc<NativeViewTarget>);

impl Deref for FrameViewTarget {
    type Target = NativeViewTarget;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
