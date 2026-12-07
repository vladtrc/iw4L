//! Native scaled render target and fullscreen presentation. The camera bridge
//! only publishes a view of the texture to the current camera implementation.
use frame::FrameState;
use glam::prelude::*;
use render_gpu::resources::colour::Rgba;
use render_gpu::resources::wgpu as rr;
use render_gpu::resources::{scaled_target::create_scaled_target, texture::TextureHandle};
use render_frontend::scene::camera_state::{
    CameraOutputMode, ClearColorConfig, ManualTextureViewHandle, RenderTarget,
};
use render_frontend::scene::{
    NativeTextureView, OverlayCameraSlot, RenderSceneState,
};

use crate::composition::RenderState;

const TARGET: ManualTextureViewHandle = ManualTextureViewHandle(0x4957_344C);

struct ScaledFrame {
    size: UVec2,
    texture: TextureHandle,
}

#[derive(Default)]
pub struct ResolutionRuntime {
    enabled: bool,
    scaled: Option<ScaledFrame>,
}

fn scaled_size(settings: &frame::GameSettings, window: UVec2) -> Option<UVec2> {
    let rows = settings.resolution.height;
    if !settings.fullscreen || rows == 0 || window.y == 0 || rows >= window.y {
        return None;
    }
    let columns =
        (u64::from(window.x) * u64::from(rows) + u64::from(window.y) / 2) / u64::from(window.y);
    Some(UVec2::new(u32::try_from(columns).ok()?.max(1), rows))
}

/// Preserve the alpha of the opaque cleared presentation target.
fn opaque_output() -> CameraOutputMode {
    CameraOutputMode::Write {
        blend_state: Some(rr::BlendState {
            color: rr::BlendComponent::REPLACE,
            alpha: rr::BlendComponent {
                src_factor: rr::BlendFactor::Zero,
                dst_factor: rr::BlendFactor::One,
                operation: rr::BlendOperation::Add,
            },
        }),
        clear_color: ClearColorConfig::Custom(Rgba::BLACK),
    }
}

impl ResolutionRuntime {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            scaled: None,
        }
    }

    fn clear(&mut self, scene: &mut RenderSceneState, render: &mut RenderState) {
        if self.scaled.take().is_none() {
            return;
        }
        scene.texture_views.remove(&TARGET);
        render.scaled_target_snapshot = None;
        scene.cameras.present = None;
    }

    fn ensure(
        &mut self,
        scene: &mut RenderSceneState,
        render: &mut RenderState,
        size: UVec2,
        logical_height: f32,
    ) -> Option<bool> {
        let device = scene.device()?.clone();
        let queue = scene.queue()?.clone();
        let limit = device.wgpu_device().limits().max_texture_dimension_2d;
        if size.x > limit || size.y > limit {
            return None;
        }
        let scale = size.y as f32 / logical_height.max(1.0);
        if let Some(current) = &self.scaled
            && current.size == size
            && current.texture.belongs_to(device.wgpu_device())
        {
            if let Some(view) = scene.texture_views.get_mut(&TARGET) {
                view.scale_factor = scale;
            }
            return Some(false);
        }
        let texture = create_scaled_target(&device, &queue, size);
        scene.texture_views.insert(
            TARGET,
            NativeTextureView {
                view: texture.view.clone(),
                size,
                scale_factor: scale,
                format: rr::TextureFormat::Rgba8UnormSrgb,
            },
        );
        render.scaled_target_snapshot = Some(texture.clone());
        self.scaled = Some(ScaledFrame { size, texture });
        if scene.cameras.present.is_none() {
            scene.cameras.present = Some(OverlayCameraSlot::overlay_2d(
                render_frontend::scene::camera_state::CameraState {
                    order: 1,
                    clear_color: ClearColorConfig::Custom(Rgba::BLACK),
                    ..Default::default()
                },
                true,
            ));
        }
        Some(true)
    }

    pub fn update(
        &mut self,
        frame: &FrameState,
        scene: &mut RenderSceneState,
        render: &mut RenderState,
    ) {
        if !self.enabled {
            return;
        }
        let settings = frame.settings.get();
        let want = frame.window.as_ref().and_then(|runtime| {
            let window = &runtime.window;
            scaled_size(settings, window.physical_size()).map(|size| (size, window.height()))
        });
        let has_lens = scene.active_camera.get().is_some();
        let changed = want
            .filter(|_| has_lens)
            .and_then(|(size, height)| self.ensure(scene, render, size, height));
        let Some(changed) = changed else {
            self.clear(scene, render);
            if let Some(cam) = scene.active_camera.get_mut()
                && !matches!(cam.camera.target, RenderTarget::Window)
            {
                cam.camera.target = RenderTarget::Window;
                cam.camera.output_mode = CameraOutputMode::default();
            }
            return;
        };
        if let Some(cam) = scene.active_camera.get_mut()
            && (changed
                || !matches!(cam.camera.target, RenderTarget::TextureView(handle) if handle == TARGET))
        {
            cam.camera.target = RenderTarget::TextureView(TARGET);
            cam.camera.output_mode = opaque_output();
        }
    }
}
