use crate::native_view::NativeFrameState;
use render_contracts::NativeDevice;
use render_contracts::capture::{
    CaptureRequests, CaptureResult, finish_capture, prepare_capture,
    resolve_capture,
};

pub use gpu_core::readback::RgbaFrame;

#[derive(Clone, Default)]
pub struct NativeCaptureRequests(CaptureRequests<Option<u64>>);

impl NativeCaptureRequests {
    pub fn enqueue(&self, callback: impl FnOnce(CaptureResult) + Send + Sync + 'static) {
        self.0.enqueue(None, Box::new(callback));
    }
    pub fn enqueue_tagged(
        &self,
        tag: Option<u64>,
        callback: impl FnOnce(CaptureResult) + Send + Sync + 'static,
    ) {
        self.0.enqueue(tag, Box::new(callback));
    }
    pub(crate) fn transfer(&self, frame: &mut NativeFrameState) {
        self.0.transfer(&mut frame.capture);
    }
}

pub(crate) fn record(device: &NativeDevice, frame: &mut NativeFrameState) {
    finish_capture(
        &mut frame.capture,
        &frame.outputs,
        device.wgpu_device(),
        &mut frame.commands.0,
        &frame.capture_completions,
    );
}

pub(crate) fn resolve(frame: &mut NativeFrameState) {
    resolve_capture(&mut frame.capture, &frame.capture_completions);
}

pub(crate) fn prepare_frame(device: &NativeDevice, frame: &mut NativeFrameState) {
    prepare_capture(
        &mut frame.outputs,
        frame
            .window
            .0
            .as_ref()
            .map(|window| (window.id, [window.settings.width, window.settings.height])),
        device.wgpu_device(),
        &mut frame.capture,
    );
}
