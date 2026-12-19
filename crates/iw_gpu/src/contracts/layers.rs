use crate::contracts::NativeViewId;

/// A native layer owns its transfer snapshot and its renderer directly.
pub trait NativeFrameLayer: std::any::Any + Send + Sync {
    fn record(
        &mut self,
        frame: NativeLayerFrame<'_>,
        encoder: &mut crate::resources::wgpu::CommandEncoder,
    );
}

/// The layer receives the actual owned view target, never a render world.
pub struct NativeLayerFrame<'a> {
    pub id: NativeViewId,
    pub target: &'a crate::contracts::FrameViewTarget,
    pub device: &'a crate::contracts::device::NativeDevice,
    pub queue: &'a crate::contracts::device::NativeQueue,
}

#[derive(Default)]
pub struct NativeFrameLayers {
    pub ui: Option<Box<dyn NativeFrameLayer>>,
    pub scaled_background: Option<Box<dyn NativeFrameLayer>>,
}
