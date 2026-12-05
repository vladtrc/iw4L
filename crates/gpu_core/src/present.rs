//! Final native texture presentation. The host supplies the output attachment,
//! including its clear/load state; the pipeline is wholly owned here.
use crate::pipeline::fullscreen_pipeline;
use std::collections::HashMap;
use wgpu::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SourceColour {
    Linear,
    Srgb,
    Oklab,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresentKey {
    pub format: TextureFormat,
    pub blend: Option<BlendState>,
    pub source: SourceColour,
}

pub struct PresentBlitter {
    device: Device,
    layout: BindGroupLayout,
    shader: ShaderModule,
    sampler: Sampler,
    pipelines: HashMap<PresentKey, RenderPipeline>,
    binding: Option<(TextureView, BindGroup)>,
}

impl PresentBlitter {
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("native present layout"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("native present shader"),
            source: ShaderSource::Wgsl(include_str!("present.wgsl").into()),
        });
        let sampler = device.create_sampler(&SamplerDescriptor::default());
        Self {
            device: device.clone(),
            layout,
            shader,
            sampler,
            pipelines: HashMap::new(),
            binding: None,
        }
    }
    pub fn belongs_to(&self, device: &Device) -> bool {
        &self.device == device
    }

    pub fn record(
        &mut self,
        encoder: &mut CommandEncoder,
        source: &TextureView,
        attachment: RenderPassColorAttachment<'_>,
        key: PresentKey,
        scissor: Option<[u32; 4]>,
    ) {
        let pipeline = self.pipelines.entry(key).or_insert_with(|| {
            fullscreen_pipeline(
                &self.device,
                "native present",
                &self.layout,
                &self.shader,
                "vs",
                match key.source {
                    SourceColour::Linear => "fs_linear",
                    SourceColour::Srgb => "fs_srgb",
                    SourceColour::Oklab => "fs_oklab",
                },
                ColorTargetState {
                    format: key.format,
                    blend: key.blend,
                    write_mask: ColorWrites::ALL,
                },
            )
        });
        if self.binding.as_ref().is_none_or(|(old, _)| old != source) {
            let bind = self.device.create_bind_group(&BindGroupDescriptor {
                label: Some("native present binding"),
                layout: &self.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(source),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.binding = Some((source.clone(), bind));
        }
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("native present"),
            color_attachments: &[Some(attachment)],
            ..Default::default()
        });
        if let Some([x, y, w, h]) = scissor {
            pass.set_scissor_rect(x, y, w, h);
        }
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.binding.as_ref().expect("source bound").1, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::{NativeTexture, TextureUpload};

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn present_preserves_alpha_and_scissor() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter =
            futures_lite::future::block_on(instance.request_adapter(&Default::default())).unwrap();
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&Default::default())).unwrap();
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let format = TextureFormat::Rgba8Unorm;
        let source = NativeTexture::upload(
            &device,
            &queue,
            TextureUpload {
                descriptor: TextureDescriptor {
                    label: None,
                    size: Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    format,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                },
                data: Some(vec![255, 0, 0, 128]),
                data_order: Default::default(),
                view: None,
                sampler: None,
                retain_cpu: false,
            },
        );
        let target = device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: 4,
                height: 1,
                depth_or_array_layers: 1,
            },
            format,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut present = PresentBlitter::new(&device);
        present.record(
            &mut encoder,
            &source.view,
            RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color {
                        r: 0.,
                        g: 0.,
                        b: 1.,
                        a: 1.,
                    }),
                    store: StoreOp::Store,
                },
            },
            PresentKey {
                format,
                blend: Some(BlendState::ALPHA_BLENDING),
                source: SourceColour::Linear,
            },
            Some([1, 0, 2, 1]),
        );
        let buffer = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 256,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(1),
                },
            },
            target.size(),
        );
        queue.submit([encoder.finish()]);
        let slice = buffer.slice(..);
        let (send, recv) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |result| {
            let _ = send.send(result);
        });
        device
            .poll(PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            })
            .unwrap();
        recv.recv_timeout(std::time::Duration::from_secs(15))
            .unwrap()
            .unwrap();
        let data = slice.get_mapped_range().unwrap();
        assert_eq!(&data[..4], &[0, 0, 255, 255]);
        assert_eq!(&data[4..8], &[128, 0, 127, 255]);
        assert_eq!(&data[8..12], &[128, 0, 127, 255]);
        assert_eq!(&data[12..16], &[0, 0, 255, 255]);
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}
