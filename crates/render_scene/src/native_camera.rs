use crate::camera_state::{CameraOutputMode, ClearColorConfig, NormalizedRenderTarget};
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use gpu_core::{present::SourceColour, wgpu};

#[derive(Clone, Copy, Debug, Default, Component, PartialEq, Eq, Hash)]
pub enum NativeMsaa {
    Off = 1,
    Sample2 = 2,
    #[default]
    Sample4 = 4,
    Sample8 = 8,
}

impl NativeMsaa {
    pub fn samples(&self) -> u32 {
        *self as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    Scene,
    Overlay,
}

/// Complete camera submission contract. The main-world projection adapter
/// publishes this value; no render-framework camera component is consumed.
#[derive(Component)]
pub struct NativeCamera {
    pub kind: ViewKind,
    pub target: Option<NormalizedRenderTarget>,
    pub physical_target_size: Option<UVec2>,
    pub viewport: Option<[u32; 4]>,
    pub order: isize,
    pub output_mode: CameraOutputMode,
    pub clear_color: ClearColorConfig,
    pub sorted_camera_index_for_target: usize,
    pub usage: wgpu::TextureUsages,
}

#[derive(Component)]
pub struct NativeView {
    pub clip_from_world: Mat4,
    pub target_format: wgpu::TextureFormat,
    pub viewport: UVec4,
    pub source: SourceColour,
}

#[derive(Component)]
pub struct NativeSceneCamera {
    pub depth_clear: Option<f32>,
}

pub struct NativeSortedCamera {
    pub entity: Entity,
    pub order: isize,
    pub target: Option<NormalizedRenderTarget>,
    pub output_mode: CameraOutputMode,
}

#[derive(Default, Resource)]
pub struct NativeSortedCameras(pub Vec<NativeSortedCamera>);
