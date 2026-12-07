//! GPU-owned scaled presentation target and retained background layer.
use crate::contracts::{NativeDevice, NativeQueue, NativeViewId, FrameViewTarget as ViewTarget};
use crate::contracts::layers::{NativeFrameLayer, NativeLayerFrame};
use crate::resources::{blit::Blitter, texture::{NativeTexture, TextureHandle, TextureUpload}, wgpu as rr};
use glam::UVec2;

#[derive(Clone, Default)]
pub struct ScaledTargetChannel(
    std::sync::Arc<std::sync::Mutex<(Option<TextureHandle>, Option<NativeViewId>)>>,
);

impl ScaledTargetChannel {
    pub fn publish(&self, texture: Option<TextureHandle>, present: Option<NativeViewId>) {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *slot = (texture, present);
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

pub fn create_scaled_target(device: &NativeDevice, queue: &NativeQueue, size: UVec2) -> TextureHandle {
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
