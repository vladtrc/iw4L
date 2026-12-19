use crate::resources::view_target::NativeViewTarget;
use std::{ops::Deref, sync::Arc};

#[derive(Clone)]
pub struct FrameViewTarget(pub Arc<NativeViewTarget>);

impl Deref for FrameViewTarget {
    type Target = NativeViewTarget;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
