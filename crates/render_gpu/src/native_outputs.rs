use bevy_ecs::prelude::*;
use gpu_core::surface::OutputAttachment;
use render_scene::camera_state::{CameraOutputMode, NormalizedRenderTarget};
use render_scene::{NativeCamera, NativeTextureViews};
use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
};

use crate::native_surface::NativeSurfaceState;

#[derive(Default, Resource)]
pub struct FrameOutputs(HashMap<NormalizedRenderTarget, OutputAttachment>);

impl Deref for FrameOutputs {
    type Target = HashMap<NormalizedRenderTarget, OutputAttachment>;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for FrameOutputs {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

pub fn clear_native_outputs(mut outputs: ResMut<FrameOutputs>) {
    outputs.clear();
}

pub fn prepare_native_outputs(
    cameras: Query<&NativeCamera>,
    surface: Res<NativeSurfaceState>,
    manual: Res<NativeTextureViews>,
    mut outputs: ResMut<FrameOutputs>,
) {
    for camera in &cameras {
        if matches!(camera.output_mode, CameraOutputMode::Skip) {
            continue;
        }
        let Some(target) = camera.target.as_ref() else {
            continue;
        };
        if outputs.contains_key(target) {
            continue;
        }
        let view = match target {
            NormalizedRenderTarget::Window(window) => surface
                .frame
                .as_ref()
                .filter(|(entity, _)| *entity == *window)
                .map(|(_, frame)| (frame.view.clone(), frame.format)),
            NormalizedRenderTarget::TextureView(id) => {
                manual.get(id).map(|view| (view.view.clone(), view.format))
            }
            NormalizedRenderTarget::None { .. } => None,
        };
        if let Some((view, format)) = view {
            outputs.insert(target.clone(), OutputAttachment::new(view, format));
        }
    }
}
