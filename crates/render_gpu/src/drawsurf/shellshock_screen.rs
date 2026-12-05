use bevy_app::prelude::App;
use bevy_ecs::prelude::{Commands, Res, Resource};
use frame::render_runtime::NativeRenderRegistration;
use render_scene::NativeDevice;
use std::{collections::HashMap, num::NonZeroU64};
use wgpu::*;

#[derive(Resource)]
pub(super) struct TemporalScreenPipeline {
    shader: ShaderModule,
    layout: BindGroupLayout,
    params: Buffer,
    sampler: Sampler,
    pipelines: HashMap<TextureFormat, RenderPipeline>,
}

impl TemporalScreenPipeline {
    fn pipeline(&mut self, device: &Device, format: TextureFormat) -> RenderPipeline {
        self.pipelines
            .entry(format)
            .or_insert_with(|| {
                gpu_core::pipeline::fullscreen_pipeline(
                    device,
                    "shellshock_screen",
                    &self.layout,
                    &self.shader,
                    "vertex",
                    "fragment",
                    ColorTargetState {
                        format,
                        blend: Some(screen_blend()),
                        write_mask: ColorWrites::ALL,
                    },
                )
            })
            .clone()
    }
}

fn screen_blend() -> BlendState {
    let blend = BlendComponent {
        src_factor: BlendFactor::SrcAlpha,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOperation::Add,
    };
    BlendState {
        color: blend,
        alpha: blend,
    }
}

struct ScreenHistory {
    texture: Texture,
    view: TextureView,
    format: TextureFormat,
    size: Extent3d,
    owner: (u32, u32, u64, u32),
    saved_ms: i32,
}

#[derive(Resource, Default)]
pub(super) struct TemporalScreenGpu {
    history: Option<ScreenHistory>,
}

pub(super) struct TemporalScreenDraw<'a> {
    pub frame: Option<hud::ShellshockScreen>,
    pub texture: &'a Texture,
    pub view: &'a TextureView,
    pub format: TextureFormat,
    pub device: &'a Device,
    pub queue: &'a Queue,
    pub pipeline: &'a mut TemporalScreenPipeline,
    pub encoder: &'a mut CommandEncoder,
}

impl TemporalScreenGpu {
    pub(super) fn draw(&mut self, draw: TemporalScreenDraw<'_>) {
        let TemporalScreenDraw {
            frame,
            texture,
            view,
            format,
            device,
            queue,
            pipeline,
            encoder,
        } = draw;
        let Some(frame) = frame.filter(|frame| frame.blend_ms > 0) else {
            self.history = None;
            return;
        };
        let size = texture.size();
        let owner = (
            frame.client,
            frame.view_client,
            frame.life_sequence,
            frame.authoritative_life,
        );
        if self.history.as_ref().is_some_and(|history| {
            history.format != format
                || history.size != size
                || history.owner != owner
                || frame.time_ms.wrapping_sub(history.saved_ms) < 0
        }) {
            self.history = None;
        }
        let render_pipeline = pipeline.pipeline(device, format);
        if let Some(history) = &self.history
            && let Some(alpha) =
                hud_iw4::shellshock_screen_alpha(frame.time_ms, history.saved_ms, frame.blend_ms)
        {
            queue.write_buffer(
                &pipeline.params,
                0,
                bytemuck::cast_slice(&[f32::from(alpha) / 255.0, 0.0, 0.0, 0.0]),
            );
            let bind = device.create_bind_group(&BindGroupDescriptor {
                label: Some("shellshock_screen"),
                layout: &pipeline.layout,
                entries: &[
                    BindGroupEntry {
                        binding: 0,
                        resource: BindingResource::TextureView(&history.view),
                    },
                    BindGroupEntry {
                        binding: 1,
                        resource: BindingResource::Sampler(&pipeline.sampler),
                    },
                    BindGroupEntry {
                        binding: 2,
                        resource: pipeline.params.as_entire_binding(),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("shellshock_screen"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&render_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        let history = self.history.get_or_insert_with(|| {
            let texture = device.create_texture(&TextureDescriptor {
                label: Some("shellshock_screen_history"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&TextureViewDescriptor::default());
            ScreenHistory {
                texture,
                view,
                format,
                size,
                owner,
                saved_ms: frame.time_ms,
            }
        });
        encoder.copy_texture_to_texture(
            texture.as_image_copy(),
            history.texture.as_image_copy(),
            size,
        );
        history.saved_ms = frame.time_ms;
    }
}

impl TemporalScreenPipeline {
    fn new(device: &Device) -> Self {
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("shellshock_screen"),
            source: ShaderSource::Wgsl(include_str!("shellshock_screen.wgsl").into()),
        });
        Self {
            shader,
            layout: device.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some("shellshock_screen"),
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
                        binding: 2,
                        visibility: ShaderStages::FRAGMENT,
                        ty: BindingType::Buffer {
                            ty: BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: NonZeroU64::new(16),
                        },
                        count: None,
                    },
                ],
            }),
            params: device.create_buffer(&BufferDescriptor {
                label: Some("shellshock_screen_alpha"),
                size: 16,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            sampler: device.create_sampler(&SamplerDescriptor {
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..Default::default()
            }),
            pipelines: HashMap::new(),
        }
    }
}

fn init(mut commands: Commands, device: Res<NativeDevice>) {
    commands.insert_resource(TemporalScreenPipeline::new(device.wgpu_device()));
}

pub(super) fn register(app: &mut App) {
    if let Some(render_app) = NativeRenderRegistration::get(app) {
        render_app.init_resource::<TemporalScreenGpu>();
    }
}

pub(super) fn initialize(world: &mut bevy_ecs::prelude::World) {
    world.run_system_cached(init).expect("native init");
}
