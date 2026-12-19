//! Native texture-to-colour-attachment scaling. The source is owned by the
//! caller; the blitter caches only the active source's bind group.
use crate::resources::{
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
