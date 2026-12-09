use crate::contracts::device::NativeGpuHandles;
pub use crate::contracts::surface::NativeSurfaceSource;
use crate::native_view::NativeFrameState;
use crate::resources::wgpu;

#[derive(Clone, Default)]
pub struct NativePresentedFrames(std::sync::Arc<std::sync::atomic::AtomicU64>);
impl NativePresentedFrames {
    pub fn count(&self) -> u64 {
        self.0.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(crate) fn increment(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

pub(crate) fn render_native_frame(
    shared: &mut crate::NativeRenderShared,
    gpu: &NativeGpuHandles,
    owner: &mut NativeFrameState,
    passes: &mut crate::NativeScenePasses,
    layers: &mut crate::contracts::layers::NativeFrameLayers,
    presented: &NativePresentedFrames,
    targeted_window: bool,
) {
    crate::native_view::render_native_graph(shared, gpu, owner, passes, layers, targeted_window);
    {
        let _span = perf::span!("render_present", "iw4l.render");
        if owner.surface.present(&mut owner.window, &gpu.queue) {
            presented.increment();
        }
    }
    {
        let _span = perf::span!("render_poll", "iw4l.render");
        let _ = gpu.device.wgpu_device().poll(wgpu::PollType::Poll);
    }
}
