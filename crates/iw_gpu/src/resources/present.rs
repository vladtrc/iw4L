//! Final native texture presentation. The host supplies the output attachment,
//! including its clear/load state; the pipeline is wholly owned here.
use crate::resources::pipeline::fullscreen_pipeline;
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
