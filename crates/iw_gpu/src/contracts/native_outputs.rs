use crate::contracts::camera_state::{CameraOutputMode, NormalizedRenderTarget};
use crate::contracts::{NativeTextureViews, native_camera::NativeCamera};
use crate::resources::surface::{OutputAttachment, SurfaceFrame};
use frame::window::NativeWindowId;
use std::{
    collections::HashMap,
    ops::{Deref, DerefMut},
};

#[derive(Default)]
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

pub fn prepare_native_outputs<'a>(
    cameras: impl IntoIterator<Item = &'a NativeCamera>,
    surface: Option<(NativeWindowId, &SurfaceFrame)>,
    manual: &NativeTextureViews,
    outputs: &mut FrameOutputs,
) {
    for camera in cameras {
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
