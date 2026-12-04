use glam::UVec2;
use wgpu::*;

pub(super) struct GradeGpu {
    pipeline: RenderPipeline,
    layout: BindGroupLayout,
    uniform: Buffer,
    sampler: Sampler,
    bloom_pipelines: Vec<RenderPipeline>,
    bloom_targets: Vec<(Texture, TextureView)>,
    pub size: UVec2,
}

impl GradeGpu {
    pub fn new(device: &Device, size: UVec2) -> Self {
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("gsc_grade"),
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
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("gsc_grade"),
            source: ShaderSource::Wgsl(include_str!("script_grade.wgsl").into()),
        });
        let pipeline = |entry, format| {
            gpu_core::pipeline::fullscreen_pipeline(
                device,
                "gsc_grade",
                &layout,
                &shader,
                "vertex",
                entry,
                ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                },
            )
        };
        let bloom_pipelines = [
            "bloom_extract",
            "bloom_downsample",
            "bloom_blur_x",
            "bloom_blur_y",
            "bloom_combine",
        ]
        .map(|entry| pipeline(entry, TextureFormat::Rgba16Float))
        .to_vec();
        let pipeline = pipeline("fragment", TextureFormat::Rgba8Unorm);
        let bloom_targets = [4, 8, 16, 16, 16, 8, 8, 8]
            .into_iter()
            .map(|divisor| {
                let texture = device.create_texture(&TextureDescriptor {
                    label: Some("vision_bloom"),
                    size: Extent3d {
                        width: (size.x / divisor).max(1),
                        height: (size.y / divisor).max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba16Float,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                });
                let view = texture.create_view(&TextureViewDescriptor::default());
                (texture, view)
            })
            .collect();
        Self {
            pipeline,
            bloom_pipelines,
            bloom_targets,
            size,
            layout,
            uniform: device.create_buffer(&BufferDescriptor {
                label: Some("gsc_grade"),
                size: 416,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&SamplerDescriptor {
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    pub fn prepare(
        &self,
        queue: &Queue,
        grading: [f32; 4],
        native: Option<asset_world::T6Vision>,
    ) -> GradeDraw<'_> {
        let mut rows = [[0.0f32; 4]; 26];
        rows[0] = grading;
        if let Some(native) = native {
            rows[1][1] = native.tone_strength;
            if let Some(film) = native.film {
                rows[1][0] = film.strength;
                rows[2..16].copy_from_slice(&film.controls);
            }
            if let Some(bloom) = native.bloom {
                rows[1][2] = bloom.strength;
                rows[16..].copy_from_slice(&bloom.controls);
            }
        }
        queue.write_buffer(&self.uniform, 0, bytemuck::cast_slice(&rows));
        let has_bloom = native.is_some_and(|vision| vision.bloom.is_some());
        GradeDraw {
            gpu: self,
            has_bloom,
        }
    }
}

pub(super) struct GradeDraw<'a> {
    gpu: &'a GradeGpu,
    has_bloom: bool,
}

impl GradeDraw<'_> {
    pub fn record(
        self,
        device: &Device,
        encoder: &mut CommandEncoder,
        source: &TextureView,
        target: &TextureView,
    ) {
        let Self { gpu, has_bloom } = self;
        let mut draw_pass = |pipeline: &RenderPipeline,
                             source: &TextureView,
                             second: &TextureView,
                             target: &TextureView| {
            let group = device.create_bind_group(&BindGroupDescriptor {
                label: Some("gsc_grade"),
                layout: &gpu.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(source),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&gpu.sampler),
                    },
                    BindGroupEntry {
                        binding: 3,
                        resource: BindingResource::TextureView(second),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: gpu.uniform.as_entire_binding(),
                    },
                ],
            });
            let attachments = [Some(RenderPassColorAttachment {
                view: target,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
                depth_slice: None,
            })];
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("gsc_grade"),
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        };
        if has_bloom {
            let image = |index: usize| &gpu.bloom_targets[index].1;
            for (pipeline, input, second, output) in [
                (0, source, source, image(0)),
                (1, image(0), image(0), image(1)),
                (1, image(1), image(1), image(2)),
                (2, image(2), image(2), image(3)),
                (3, image(3), image(3), image(4)),
                (4, image(1), image(4), image(5)),
                (2, image(5), image(5), image(6)),
                (3, image(6), image(6), image(7)),
            ] {
                draw_pass(&gpu.bloom_pipelines[pipeline], input, second, output);
            }
        }
        draw_pass(
            &gpu.pipeline,
            source,
            if has_bloom {
                &gpu.bloom_targets[7].1
            } else {
                source
            },
            target,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn native_grade_pipeline_records_without_asset_server() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&RequestAdapterOptions::default()),
        )
        .expect("GPU adapter");
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor::default()))
                .expect("GPU device");
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let grade = GradeGpu::new(&device, UVec2::splat(16));
        let source = gpu_core::texture::ColourTarget::new(&device, "grade source", 16, 16);
        let target = gpu_core::texture::ColourTarget::new(&device, "grade target", 16, 16);
        let mut encoder = device.create_command_encoder(&Default::default());
        grade.prepare(&queue, [0.0, 1.0, 0.0, 1.0], None).record(
            &device,
            &mut encoder,
            &source.linear,
            &target.linear,
        );
        queue.submit([encoder.finish()]);
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}
