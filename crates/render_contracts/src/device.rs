use gpu_core::wgpu;
use std::ops::Deref;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug)]
pub struct NativeDevice(pub wgpu::Device);

impl NativeDevice {
    pub fn wgpu_device(&self) -> &wgpu::Device {
        &self.0
    }
}

impl Deref for NativeDevice {
    type Target = wgpu::Device;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone)]
pub struct NativeQueue(pub wgpu::Queue);

impl Deref for NativeQueue {
    type Target = wgpu::Queue;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone)]
pub struct NativeAdapter(pub wgpu::Adapter);

impl Deref for NativeAdapter {
    type Target = wgpu::Adapter;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug)]
pub struct NativeAdapterInfo(pub wgpu::AdapterInfo);

impl Deref for NativeAdapterInfo {
    type Target = wgpu::AdapterInfo;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
