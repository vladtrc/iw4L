//! Owned vertex descriptions for deferred native pipeline creation.

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct VertexLayout {
    pub array_stride: wgpu::BufferAddress,
    pub step_mode: wgpu::VertexStepMode,
    pub attributes: Vec<wgpu::VertexAttribute>,
}

impl VertexLayout {
    pub fn as_wgpu(&self) -> wgpu::VertexBufferLayout<'_> {
        wgpu::VertexBufferLayout {
            array_stride: self.array_stride,
            step_mode: self.step_mode,
            attributes: &self.attributes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn fullscreen_pipeline_records_native_draw() {
        use wgpu::*;
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&RequestAdapterOptions::default()),
        )
        .expect("GPU adapter");
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor::default()))
                .expect("GPU device");
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let layout = BindingLayout::new("empty layout", &[]).create(&device);
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("synthetic triangle"),
            source: ShaderSource::Wgsl(
                r#"
                @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
                    let p = array<vec2<f32>, 3>(vec2(-1., -1.), vec2(3., -1.), vec2(-1., 3.));
                    return vec4(p[i], 0., 1.);
                }
                @fragment fn fs() -> @location(0) vec4<f32> {
                    return vec4(1., 0., 0., 1.);
                }
            "#
                .into(),
            ),
        });
        let pipeline = fullscreen_pipeline(
            &device,
            "synthetic pipeline",
            &layout,
            &shader,
            "vs",
            "fs",
            ColorTargetState {
                format: TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: ColorWrites::ALL,
            },
        );
        let target = crate::texture::ColourTarget::new(&device, "synthetic framebuffer", 4, 4);
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &target.linear,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        queue.submit([encoder.finish()]);
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }

    #[test]
    fn owned_binding_layout_is_a_stable_key() {
        let layout = BindingLayout::new(
            "test layout",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: std::num::NonZeroU64::new(16),
                },
                count: None,
            }],
        );
        let mut map = std::collections::HashMap::new();
        map.insert(layout.clone(), 1);
        assert_eq!(map.get(&layout), Some(&1));
        let mut different = layout.clone();
        different.entries[0].visibility = wgpu::ShaderStages::FRAGMENT;
        assert!(!map.contains_key(&different));
    }

    #[test]
    fn borrowed_layout_preserves_owned_attributes() {
        let layout = VertexLayout {
            array_stride: 16,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: vec![wgpu::VertexAttribute {
                format: wgpu::VertexFormat::Float32x4,
                offset: 0,
                shader_location: 3,
            }],
        };
        let raw = layout.as_wgpu();
        assert_eq!(raw.array_stride, 16);
        assert_eq!(raw.step_mode, wgpu::VertexStepMode::Instance);
        assert_eq!(raw.attributes, layout.attributes.as_slice());
    }
}

/// An owned layout description suitable for use as a pipeline cache key.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BindingLayout {
    pub label: &'static str,
    pub entries: Vec<wgpu::BindGroupLayoutEntry>,
}

impl BindingLayout {
    pub fn new(label: &'static str, entries: &[wgpu::BindGroupLayoutEntry]) -> Self {
        Self {
            label,
            entries: entries.to_vec(),
        }
    }

    pub fn create(&self, device: &wgpu::Device) -> wgpu::BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(self.label),
            entries: &self.entries,
        })
    }
}

/// Create a native pipeline for a full-screen triangle generated by vertex index.
pub fn fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    shader: &wgpu::ShaderModule,
    vertex_entry: &str,
    fragment_entry: &str,
    target: wgpu::ColorTargetState,
) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex_entry),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fragment_entry),
            targets: &[Some(target)],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}
