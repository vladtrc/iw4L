use gpu_core::commands::CommandBatch;

#[derive(Default)]
pub struct NativeCommands(pub CommandBatch);

#[derive(Clone)]
pub struct NativeTimingRecorder(pub std::sync::Arc<gpu_core::timing::TimingRecorder>);

#[derive(Clone, Default)]
pub struct NativeTimingResults(
    std::sync::Arc<std::sync::Mutex<Option<gpu_core::timing::TimingBatch>>>,
);

impl NativeTimingResults {
    pub fn latest(&self) -> Option<gpu_core::timing::TimingBatch> {
        self.0.lock().expect("native timing results").clone()
    }

    pub fn publish(&self, batch: gpu_core::timing::TimingBatch) {
        let mut latest = self.0.lock().expect("native timing results");
        if latest
            .as_ref()
            .is_none_or(|previous| batch.frame > previous.frame)
        {
            *latest = Some(batch);
        }
    }
}

/// An explicitly owned, lazily allocated encoder for a native pass.
pub struct NativeRenderContext {
    device: crate::device::NativeDevice,
    diagnostics: Option<NativeTimingRecorder>,
    label: &'static str,
    encoder: Option<gpu_core::wgpu::CommandEncoder>,
}

impl NativeRenderContext {
    pub fn new(
        device: crate::device::NativeDevice,
        diagnostics: Option<NativeTimingRecorder>,
        label: &'static str,
    ) -> Self {
        Self {
            device,
            diagnostics,
            label,
            encoder: None,
        }
    }
    pub fn with_encoder(
        device: crate::device::NativeDevice,
        diagnostics: Option<NativeTimingRecorder>,
        label: &'static str,
        encoder: Option<gpu_core::wgpu::CommandEncoder>,
    ) -> Self {
        Self {
            device,
            diagnostics,
            label,
            encoder,
        }
    }
    pub fn render_device(&self) -> &crate::device::NativeDevice {
        &self.device
    }
    pub fn diagnostic_recorder(&self) -> Option<std::sync::Arc<gpu_core::timing::TimingRecorder>> {
        self.diagnostics.as_ref().map(|recorder| recorder.0.clone())
    }
    pub fn command_encoder(&mut self) -> &mut gpu_core::wgpu::CommandEncoder {
        self.encoder.get_or_insert_with(|| {
            self.device
                .create_command_encoder(&gpu_core::wgpu::CommandEncoderDescriptor {
                    label: Some(self.label),
                })
        })
    }
    pub fn into_encoder(self) -> Option<gpu_core::wgpu::CommandEncoder> {
        self.encoder
    }
}
