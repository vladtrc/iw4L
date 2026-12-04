//! Native texture-to-colour-attachment scaling. The source is owned by the
//! caller; the blitter caches only the active source's bind group.
use crate::{
    pipeline::fullscreen_pipeline,
    texture::{NativeTexture, TextureHandle},
};
use std::{
    collections::HashMap,
    sync::{Arc, Weak},
};
use wgpu::*;

pub struct Blitter {
    device: Device,
    layout: BindGroupLayout,
    shader: ShaderModule,
    sampler: Sampler,
    pipelines: HashMap<(TextureFormat, bool), RenderPipeline>,
    source: Option<(Weak<NativeTexture>, BindGroup)>,
}

impl Blitter {
    pub fn new(device: &Device) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("native blit bindings"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("native blit shader"),
            source: ShaderSource::Wgsl(include_str!("blit.wgsl").into()),
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("native blit sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        Self {
            device: device.clone(),
            layout,
            shader,
            sampler,
            pipelines: HashMap::new(),
            source: None,
        }
    }

    pub fn belongs_to(&self, device: &Device) -> bool {
        &self.device == device
    }

    pub fn record(
        &mut self,
        encoder: &mut CommandEncoder,
        source: &TextureHandle,
        target: &TextureView,
        format: TextureFormat,
    ) -> bool {
        self.record_inner(encoder, source, target, format, false)
    }

    /// The caller's non-sRGB attachment contains display-encoded RGB rather
    /// than linear RGB. Convert the sRGB source's decoded samples back to
    /// display values; sRGB hardware attachments handle this automatically.
    pub fn record_display(
        &mut self,
        encoder: &mut CommandEncoder,
        source: &TextureHandle,
        target: &TextureView,
        format: TextureFormat,
    ) -> bool {
        let encode = source.texture.format().is_srgb() && !format.is_srgb();
        self.record_inner(encoder, source, target, format, encode)
    }

    fn record_inner(
        &mut self,
        encoder: &mut CommandEncoder,
        source: &TextureHandle,
        target: &TextureView,
        format: TextureFormat,
        encode: bool,
    ) -> bool {
        if !source.belongs_to(&self.device)
            || source.dimension != TextureViewDimension::D2
            || source.texture.sample_count() != 1
        {
            return false;
        }
        let pipeline = self.pipelines.entry((format, encode)).or_insert_with(|| {
            fullscreen_pipeline(
                &self.device,
                "native fullscreen blit",
                &self.layout,
                &self.shader,
                "vs",
                if encode { "fs_encode_srgb" } else { "fs" },
                ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                },
            )
        });
        if self
            .source
            .as_ref()
            .is_none_or(|(old, _)| old.upgrade().is_none_or(|old| !Arc::ptr_eq(&old, source)))
        {
            let bind = self.device.create_bind_group(&BindGroupDescriptor {
                label: Some("native blit source"),
                layout: &self.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&source.view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            self.source = Some((Arc::downgrade(source), bind));
        }
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("native fullscreen blit"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                depth_slice: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.source.as_ref().expect("source binding").1, &[]);
        pass.draw(0..3, 0..1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::texture::TextureUpload;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn fullscreen_scaling_is_opaque() {
        verify_scaling(TextureFormat::Rgba8Unorm, false);
    }

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn display_scaling_preserves_srgb_bytes() {
        verify_scaling(TextureFormat::Rgba8UnormSrgb, true);
    }

    fn verify_scaling(source_format: TextureFormat, display: bool) {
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
                    format: source_format,
                    dimension: TextureDimension::D2,
                    mip_level_count: 1,
                    sample_count: 1,
                    usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                data: Some(vec![10, 60, 200, 0]),
                data_order: Default::default(),
                view: None,
                sampler: None,
                retain_cpu: false,
            },
        );
        let destination = device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width: 4,
                height: 3,
                depth_or_array_layers: 1,
            },
            format,
            dimension: TextureDimension::D2,
            mip_level_count: 1,
            sample_count: 1,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let buffer = device.create_buffer(&BufferDescriptor {
            label: None,
            size: 768,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        let mut blitter = Blitter::new(&device);
        let view = destination.create_view(&Default::default());
        assert!(if display {
            blitter.record_display(&mut encoder, &source, &view, format)
        } else {
            blitter.record(&mut encoder, &source, &view, format)
        });
        encoder.copy_texture_to_buffer(
            destination.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: Some(3),
                },
            },
            destination.size(),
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
        for row in 0..3 {
            for pixel in data[row * 256..row * 256 + 16].chunks_exact(4) {
                for (actual, expected) in pixel.iter().zip([10u8, 60, 200, 255]) {
                    assert!(actual.abs_diff(expected) <= 1, "{pixel:?}");
                }
            }
        }
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}
