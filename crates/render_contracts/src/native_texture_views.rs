use crate::camera_state::ManualTextureViewHandle;
use glam::UVec2;
use gpu_core::wgpu::{TextureFormat, TextureView};
use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
};

#[derive(Clone)]
pub struct NativeTextureView {
    pub view: TextureView,
    pub size: UVec2,
    pub scale_factor: f32,
    pub format: TextureFormat,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Default)]
pub struct NativeTextureViews(HashMap<ManualTextureViewHandle, NativeTextureView>);

impl Deref for NativeTextureViews {
    type Target = HashMap<ManualTextureViewHandle, NativeTextureView>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for NativeTextureViews {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
