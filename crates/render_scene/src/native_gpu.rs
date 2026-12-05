use crate::scene_value::SceneValue;
use gpu_core::device::GpuRuntime;

pub use render_contracts::device::NativeDevice as NativeDeviceValue;
pub type NativeDevice = SceneValue<NativeDeviceValue>;
pub type NativeQueue = SceneValue<render_contracts::NativeQueue>;
pub type NativeAdapter = SceneValue<render_contracts::NativeAdapter>;
pub type NativeAdapterInfo = SceneValue<render_contracts::NativeAdapterInfo>;

pub fn publish_native_gpu(world: &mut bevy_ecs::prelude::World, gpu: &GpuRuntime) {
    let handles = render_contracts::device::NativeGpuHandles::from(gpu);
    world.insert_resource(NativeDevice::wrap(handles.device));
    world.insert_resource(NativeQueue::wrap(handles.queue));
    world.insert_resource(NativeAdapter::wrap(handles.adapter));
    world.insert_resource(NativeAdapterInfo::wrap(
        render_contracts::NativeAdapterInfo(gpu.info.clone()),
    ));
}
