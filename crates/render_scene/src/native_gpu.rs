use bevy_ecs::prelude::Resource;
use gpu_core::{device::GpuRuntime, wgpu};
use std::ops::Deref;

#[derive(Resource, Clone, Debug)]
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

#[derive(Resource, Clone)]
pub struct NativeQueue(pub wgpu::Queue);

impl Deref for NativeQueue {
    type Target = wgpu::Queue;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Clone)]
pub struct NativeAdapter(pub wgpu::Adapter);

impl Deref for NativeAdapter {
    type Target = wgpu::Adapter;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

#[derive(Resource, Clone, Debug)]
pub struct NativeAdapterInfo(pub wgpu::AdapterInfo);

impl Deref for NativeAdapterInfo {
    type Target = wgpu::AdapterInfo;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// Publish handles to the application and frame adapters. The actual
/// instance/device lifetime remains owned by GpuRuntime.
pub fn publish_native_gpu(world: &mut bevy_ecs::prelude::World, gpu: &GpuRuntime) {
    world.insert_resource(NativeDevice(gpu.device.clone()));
    world.insert_resource(NativeQueue(gpu.queue.clone()));
    world.insert_resource(NativeAdapter(gpu.adapter.clone()));
    world.insert_resource(NativeAdapterInfo(gpu.info.clone()));
}
