//! Native scaled render target and fullscreen presentation. The camera bridge
//! only publishes a view of the texture to the current camera implementation.
use frame::FrameState;
use render_gpu::contracts::layers::{NativeFrameLayer, NativeLayerFrame};
use render_gpu::contracts::native_camera::NativeViewId;
use glam::prelude::*;
use render_gpu::resources::colour::Rgba;
use render_gpu::resources::wgpu as rr;
use render_gpu::resources::{
    blit::Blitter,
    texture::{NativeTexture, TextureHandle, TextureUpload},
};
use render_frontend::scene::FrameViewTarget as ViewTarget;
use render_frontend::scene::camera_state::{
    CameraOutputMode, ClearColorConfig, ManualTextureViewHandle, RenderTarget,
};
use render_frontend::scene::{
    NativeDevice, NativeQueue, NativeTextureView, OverlayCameraSlot, RenderSceneState,
    VIEW_ID_PRESENT,
};

use crate::RenderState;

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

#[derive(Clone, Default)]
pub struct ScaledTargetChannel(
    std::sync::Arc<std::sync::Mutex<(Option<TextureHandle>, Option<NativeViewId>)>>,
);

impl ScaledTargetChannel {
    pub fn update(&self, render: &RenderState, scene: &RenderSceneState) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        slot.0 = render.scaled_target_snapshot.clone();
        slot.1 = scene.cameras.present.is_some().then_some(VIEW_ID_PRESENT);
    }

    pub fn layer(&self) -> ExtractedScaledTarget {
        ExtractedScaledTarget {
            channel: self.clone(),
            blitter: None,
        }
    }
}

#[derive(Default)]
pub struct ExtractedScaledTarget {
    channel: ScaledTargetChannel,
    blitter: Option<Blitter>,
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

fn target_texture(device: &NativeDevice, queue: &NativeQueue, size: UVec2) -> TextureHandle {
    NativeTexture::upload(
        device.wgpu_device(),
        queue,
        TextureUpload {
            descriptor: rr::TextureDescriptor {
                label: Some("native scaled frame"),
                size: rr::Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                format: rr::TextureFormat::Rgba8UnormSrgb,
                dimension: rr::TextureDimension::D2,
                mip_level_count: 1,
                sample_count: 1,
                usage: rr::TextureUsages::RENDER_ATTACHMENT
                    | rr::TextureUsages::TEXTURE_BINDING
                    | rr::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
            data: None,
            data_order: Default::default(),
            view: None,
            sampler: None,
            retain_cpu: false,
        },
    )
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
        let texture = target_texture(&device, &queue, size);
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

impl NativeFrameLayer for ExtractedScaledTarget {
    fn record(&mut self, frame: NativeLayerFrame<'_>) -> Option<rr::CommandEncoder> {
        let (texture, present) = {
            let slot = self.channel.0.lock().unwrap_or_else(|e| e.into_inner());
            (slot.0.clone(), slot.1)
        };
        if present != Some(frame.id) {
            return None;
        }
        let texture = texture?;
        Some(record_scaled_target(
            frame.target,
            &texture,
            frame.device.wgpu_device(),
            &mut self.blitter,
        ))
    }
}

fn record_scaled_target(
    target: &ViewTarget,
    texture: &TextureHandle,
    device: &rr::Device,
    blitter: &mut Option<Blitter>,
) -> rr::CommandEncoder {
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(Blitter::new(device));
    }
    let attachment = target.get_unsampled_color_attachment();
    let mut encoder = device.create_command_encoder(&rr::CommandEncoderDescriptor {
        label: Some("native scaled background"),
    });
    blitter
        .as_mut()
        .expect("native presentation")
        .record_display(
            &mut encoder,
            texture,
            attachment.view,
            target.main_texture_format(),
        );
    encoder
}
