use crate::resources::commands::CommandBatch;

#[derive(Default)]
pub struct NativeCommands(pub CommandBatch);

#[derive(Clone)]
pub struct NativeTimingRecorder(pub std::sync::Arc<crate::resources::timing::TimingRecorder>);

#[derive(Clone, Default)]
pub struct NativeTimingResults(
    std::sync::Arc<std::sync::Mutex<Option<crate::resources::timing::TimingBatch>>>,
);

impl NativeTimingResults {
    pub fn latest(&self) -> Option<crate::resources::timing::TimingBatch> {
        self.0.lock().expect("native timing results").clone()
    }

    pub fn publish(&self, batch: crate::resources::timing::TimingBatch) {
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
    device: crate::contracts::device::NativeDevice,
    diagnostics: Option<NativeTimingRecorder>,
    label: &'static str,
    encoder: Option<crate::resources::wgpu::CommandEncoder>,
}

impl NativeRenderContext {
    pub fn new(
        device: crate::contracts::device::NativeDevice,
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
        device: crate::contracts::device::NativeDevice,
        diagnostics: Option<NativeTimingRecorder>,
        label: &'static str,
        encoder: Option<crate::resources::wgpu::CommandEncoder>,
    ) -> Self {
        Self {
            device,
            diagnostics,
            label,
            encoder,
        }
    }
    pub fn render_device(&self) -> &crate::contracts::device::NativeDevice {
        &self.device
    }
    pub fn diagnostic_recorder(
        &self,
    ) -> Option<std::sync::Arc<crate::resources::timing::TimingRecorder>> {
        self.diagnostics.as_ref().map(|recorder| recorder.0.clone())
    }
    pub fn command_encoder(&mut self) -> &mut crate::resources::wgpu::CommandEncoder {
        self.encoder.get_or_insert_with(|| {
            self.device
                .create_command_encoder(&crate::resources::wgpu::CommandEncoderDescriptor {
                    label: Some(self.label),
                })
        })
    }
    pub fn into_encoder(self) -> Option<crate::resources::wgpu::CommandEncoder> {
        self.encoder
    }
}
