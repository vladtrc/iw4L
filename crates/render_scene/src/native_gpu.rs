use gpu_core::device::GpuRuntime;
pub use render_contracts::device::{NativeAdapter, NativeAdapterInfo, NativeDevice, NativeQueue};

/// Publish handles to the application and frame adapters. The actual
/// instance/device lifetime remains owned by GpuRuntime.
pub fn publish_native_gpu(world: &mut bevy_ecs::prelude::World, gpu: &GpuRuntime) {
    world.insert_resource(NativeDevice(gpu.device.clone()));
    world.insert_resource(NativeQueue(gpu.queue.clone()));
    world.insert_resource(NativeAdapter(gpu.adapter.clone()));
    world.insert_resource(NativeAdapterInfo(gpu.info.clone()));
}
