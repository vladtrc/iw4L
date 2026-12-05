use crate::NativeDevice;
use bevy_ecs::prelude::*;
use bevy_ecs::{
    system::{Deferred, SystemBuffer, SystemMeta, SystemName, SystemParam},
    world::DeferredWorld,
};
use gpu_core::wgpu::{CommandEncoder, CommandEncoderDescriptor};
pub use render_contracts::commands::{NativeCommands, NativeTimingRecorder, NativeTimingResults};

#[derive(Default)]
struct PassEncoder {
    encoder: Option<CommandEncoder>,
}

impl SystemBuffer for PassEncoder {
    fn queue(&mut self, _: &SystemMeta, mut world: DeferredWorld) {
        if let Some(encoder) = self.encoder.take() {
            world
                .resource_mut::<NativeCommands>()
                .0
                .push_encoder(encoder);
        }
    }
}

/// Schedule adapter only: the command batch owns all native encoder handles.
/// Deferred insertion retains stage order independent of system execution order.
#[derive(SystemParam)]
pub struct NativeRenderContext<'w, 's> {
    state: Deferred<'s, PassEncoder>,
    name: SystemName,
    device: Res<'w, NativeDevice>,
    diagnostics: Option<Res<'w, NativeTimingRecorder>>,
}

impl<'w, 's> NativeRenderContext<'w, 's> {
    pub fn render_device(&self) -> &NativeDevice {
        &self.device
    }

    pub fn diagnostic_recorder(&self) -> Option<&'w gpu_core::timing::TimingRecorder> {
        self.diagnostics
            .as_ref()
            .map(Res::clone)
            .map(|recorder| recorder.into_inner().0.as_ref())
    }

    pub fn command_encoder(&mut self) -> &mut CommandEncoder {
        let device = self.device.wgpu_device();
        let name = self.name.as_str();
        self.state.encoder.get_or_insert_with(|| {
            device.create_command_encoder(&CommandEncoderDescriptor { label: Some(name) })
        })
    }
}
