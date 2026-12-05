use gpu_core::commands::CommandBatch;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default)]
pub struct NativeCommands(pub CommandBatch);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone)]
pub struct NativeTimingRecorder(pub std::sync::Arc<gpu_core::timing::TimingRecorder>);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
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
