use crate::scene_value::SceneValue;
use gpu_core::device::GpuRuntime;

pub use render_contracts::device::NativeDevice as NativeDeviceValue;
pub type NativeDevice = SceneValue<NativeDeviceValue>;
pub type NativeQueue = SceneValue<render_contracts::NativeQueue>;
pub type NativeAdapter = SceneValue<render_contracts::NativeAdapter>;
pub type NativeAdapterInfo = SceneValue<render_contracts::NativeAdapterInfo>;

#[derive(Clone)]
pub struct NativeGpuResources {
    pub device: NativeDevice,
    pub queue: NativeQueue,
    pub adapter: NativeAdapter,
    pub adapter_info: NativeAdapterInfo,
}

impl NativeGpuResources {
    pub fn from_runtime(gpu: &GpuRuntime) -> Self {
        let handles = render_contracts::device::NativeGpuHandles::from(gpu);
        Self {
            device: NativeDevice::wrap(handles.device),
            queue: NativeQueue::wrap(handles.queue),
            adapter: NativeAdapter::wrap(handles.adapter),
            adapter_info: NativeAdapterInfo::wrap(render_contracts::NativeAdapterInfo(
                gpu.info.clone(),
            )),
        }
    }
}
