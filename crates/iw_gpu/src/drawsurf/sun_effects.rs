use super::{NativeRenderShared, NativeScenePass};
use crate::contracts::NativeQueue;
use crate::contracts::NativeRenderContext as RenderContext;
use crate::contracts::device::NativeGpuHandles;
use crate::contracts::native_camera::{FrameCamera, NativeViewId};
use crate::contracts::SunEffectsFrame;
use std::num::NonZeroU64;
use wgpu::*;

use super::gpu_resources::RuntimeUploadedImageRegistry;

const PARAMS_SIZE: u64 = 80;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SunParamsGpu {
    clip: [f32; 4],
    viewport: [f32; 4],
    fade: [f32; 4],
    blind: [f32; 4],
    glare: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum SunPass {
    History,
    Sprite,
    Flare,
    Blind,
}

struct SunTarget {
    _texture: Texture,
    view: TextureView,
}

struct SunEffectsGpu {
    layout: BindGroupLayout,
    params: Buffer,
    sampler: Sampler,
    white: SunTarget,
    history: [SunTarget; 2],
    slot: u32,
    history_valid: bool,
    pipelines: [RenderPipeline; 4],
}

fn create_sun_pipeline(
    device: &Device,
    shader: &ShaderModule,
    layout: &BindGroupLayout,
    pass: SunPass,
) -> RenderPipeline {
    let additive = Some(BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        },
    });
    let (vertex, fragment, blend, label, format) = match pass {
        SunPass::History => (
            "vs_history",
            "fs_history",
            None,
            "iw4_sun_history",
            TextureFormat::Rgba16Float,
        ),
        SunPass::Sprite => (
            "vs_billboard",
            "fs_sprite",
            additive,
            "iw4_sun_sprite",
            TextureFormat::Rgba8Unorm,
        ),
        SunPass::Flare => (
            "vs_flare",
            "fs_flare",
            additive,
            "iw4_sun_flare",
            TextureFormat::Rgba8Unorm,
        ),
        SunPass::Blind => (
            "vs_blind",
            "fs_blind",
            None,
            "iw4_sun_blind",
            TextureFormat::Rgba8Unorm,
        ),
    };
    crate::resources::pipeline::fullscreen_pipeline(
        device,
        label,
        layout,
        shader,
        vertex,
        fragment,
        ColorTargetState {
            format,
            blend,
            write_mask: ColorWrites::ALL,
        },
    )
}

const SINGLE_TEXEL: Extent3d = Extent3d {
    width: 1,
    height: 1,
    depth_or_array_layers: 1,
};

fn sun_target(
    device: &Device,
    label: &str,
    format: TextureFormat,
    usage: TextureUsages,
) -> SunTarget {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: SINGLE_TEXEL,
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    SunTarget {
        _texture: texture,
        view,
    }
}

fn history_target(device: &Device, label: &'static str) -> SunTarget {
    sun_target(
        device,
        label,
        TextureFormat::Rgba16Float,
        TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
    )
}

fn white_target(device: &Device, queue: &Queue) -> SunTarget {
    let target = sun_target(
        device,
        "iw4_sun_white",
        TextureFormat::Rgba8Unorm,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
    );
    queue.write_texture(
        target._texture.as_image_copy(),
        &[255, 255, 255, 255],
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256),
            rows_per_image: Some(1),
        },
        SINGLE_TEXEL,
    );
    target
}

impl SunEffectsGpu {
    fn new(device: &Device, queue: &Queue) -> Self {
        let params = device.create_buffer(&BufferDescriptor {
            label: Some("iw4_sun_params"),
            size: PARAMS_SIZE,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sun_sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("iw4_sun_sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let texture = |binding, sample_type| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::VERTEX_FRAGMENT,
            ty: BindingType::Texture {
                sample_type,
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("iw4_sun_effects"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(PARAMS_SIZE),
                    },
                    count: None,
                },
                texture(1, TextureSampleType::Depth),
                texture(2, TextureSampleType::Float { filterable: true }),
                texture(3, TextureSampleType::Float { filterable: true }),
                BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ShaderStages::VERTEX_FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                texture(5, TextureSampleType::Float { filterable: true }),
            ],
        });
        let shader = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("iw4_sun_effects"),
            source: ShaderSource::Wgsl(include_str!("sun_effects.wgsl").into()),
        });
        let pipelines = [
            SunPass::History,
            SunPass::Sprite,
            SunPass::Flare,
            SunPass::Blind,
        ]
        .map(|pass| create_sun_pipeline(device, &shader, &layout, pass));
        Self {
            layout,
            params,
            sampler: sun_sampler,
            white: white_target(device, queue),
            history: [
                history_target(device, "iw4_sun_history_a"),
                history_target(device, "iw4_sun_history_b"),
            ],
            slot: 0,
            history_valid: false,
            pipelines,
        }
    }
}

fn uploaded_view(
    uploaded: &RuntimeUploadedImageRegistry,
    image: Option<u32>,
) -> Option<&wgpu::TextureView> {
    let slot = image? as usize;
    uploaded
        .material_images
        .get(slot)?
        .as_ref()?
        .as_ref()
        .ok()
        .map(|view| &view.view)
}

fn pack_params(frame: &SunEffectsFrame) -> SunParamsGpu {
    SunParamsGpu {
        clip: frame.clip,
        viewport: [
            frame.viewport_w,
            frame.viewport_h,
            frame.sprite_size,
            frame.flare_size,
        ],
        fade: [
            frame.flare_alpha,
            frame.dt_ms as f32,
            frame.flare_fade_in_ms as f32,
            frame.flare_fade_out_ms as f32,
        ],
        blind: [
            frame.blind_goal,
            frame.blind_fade_in_ms as f32,
            frame.blind_fade_out_ms as f32,
            frame.glare_goal,
        ],
        glare: [
            frame.glare_fade_in_ms as f32,
            frame.glare_fade_out_ms as f32,
            if frame.camera_cut { 1.0 } else { 0.0 },
            if frame.behind_camera { 1.0 } else { 0.0 },
        ],
    }
}

fn bind_sun(
    gpu: &SunEffectsGpu,
    device: &Device,
    depth: &wgpu::TextureView,
    history: &wgpu::TextureView,
    color: &wgpu::TextureView,
    scene: &wgpu::TextureView,
) -> BindGroup {
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("iw4_sun_effects"),
        layout: &gpu.layout,
        entries: &[
            BindGroupEntry {
                binding: 0,
                resource: gpu.params.as_entire_binding(),
            },
            BindGroupEntry {
                binding: 1,
                resource: BindingResource::TextureView(depth),
            },
            BindGroupEntry {
                binding: 2,
                resource: BindingResource::TextureView(history),
            },
            BindGroupEntry {
                binding: 3,
                resource: BindingResource::TextureView(color),
            },
            BindGroupEntry {
                binding: 4,
                resource: BindingResource::Sampler(&gpu.sampler),
            },
            BindGroupEntry {
                binding: 5,
                resource: BindingResource::TextureView(scene),
            },
        ],
    })
}

fn cleared_attachment(view: &TextureView) -> RenderPassColorAttachment<'_> {
    RenderPassColorAttachment {
        view,
        resolve_target: None,
        ops: Operations {
            load: LoadOp::Clear(Color::BLACK),
            store: StoreOp::Store,
        },
        depth_slice: None,
    }
}

fn draw_sun_pass(
    encoder: &mut CommandEncoder,
    label: &str,
    attachment: RenderPassColorAttachment<'_>,
    pipeline: &RenderPipeline,
    bind: &BindGroup,
    vertices: u32,
) {
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(attachment)],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, bind, &[]);
    pass.draw(0..vertices, 0..1);
}

fn draw_sun_effects(
    view: &FrameCamera,
    context: &mut RenderContext,
    frame: &super::PublishedRenderFrame,
    gpu: &mut SunEffectsGpu,
    queue: &NativeQueue,
    uploaded: &RuntimeUploadedImageRegistry,
) {
    let Some(def) = frame.world().sun_effects else {
        return;
    };
    let Some(sun) = frame.sun_effects else {
        return;
    };
    let [history_pipe, sprite_pipe, flare_pipe, blind_pipe] = &gpu.pipelines;
    let (Some(target), Some(depth)) = (view.target.as_ref(), view.depth.as_ref()) else {
        return;
    };
    let extracted = &view.view;
    if extracted.viewport.z == 0 || extracted.viewport.w == 0 {
        return;
    }
    let colour_ok = target.main_texture_format() == TextureFormat::Rgba8Unorm;
    let write = gpu.slot as usize;
    let read = 1 - write;
    queue.write_buffer(&gpu.params, 0, bytemuck::bytes_of(&pack_params(&sun)));
    let device = context.render_device().clone();
    let encoder = context.command_encoder();
    if !gpu.history_valid {
        // The temporal history is match-owned, even though its textures and
        // pipeline allocations may be reused across a scope boundary.
        let mut attachment = cleared_attachment(&gpu.history[read].view);
        attachment.ops.load = LoadOp::Clear(Color::TRANSPARENT);
        let _clear = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("sun temporal history reset"),
            color_attachments: &[Some(attachment)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    let history_bind = bind_sun(
        &gpu,
        device.wgpu_device(),
        depth.view(),
        &gpu.history[read].view,
        &gpu.white.view,
        &gpu.white.view,
    );
    draw_sun_pass(
        encoder,
        "iw4_sun_history",
        cleared_attachment(&gpu.history[write].view),
        history_pipe,
        &history_bind,
        3,
    );

    let in_front = sun.view_dot > 0.0 && !sun.behind_camera;
    for (image, visible, pipeline, label) in [
        (
            def.sprite_image,
            in_front && sun.sprite_size > 0.0,
            sprite_pipe,
            "iw4_sun_sprite",
        ),
        (
            def.flare_image,
            in_front && sun.flare_alpha > 1e-4 && sun.flare_size > 0.0,
            flare_pipe,
            "iw4_sun_flare",
        ),
    ] {
        if colour_ok && let (Some(color), true) = (uploaded_view(uploaded, image), visible) {
            let bind = bind_sun(
                gpu,
                device.wgpu_device(),
                depth.view(),
                &gpu.history[write].view,
                color,
                &gpu.white.view,
            );
            draw_sun_pass(
                encoder,
                label,
                target.get_unsampled_color_attachment(),
                pipeline,
                &bind,
                6,
            );
        }
    }

    let need_blind = colour_ok && (def.blind_max_darken > 0.0 || def.glare_max_lighten > 0.0);
    if need_blind {
        let post = target.post_process_write();
        let bind = bind_sun(
            &gpu,
            device.wgpu_device(),
            depth.view(),
            &gpu.history[write].view,
            &gpu.white.view,
            post.source,
        );
        draw_sun_pass(
            encoder,
            "iw4_sun_blind",
            cleared_attachment(post.destination),
            blind_pipe,
            &bind,
            3,
        );
    }
    gpu.slot = 1 - gpu.slot;
    gpu.history_valid = true;
}

#[derive(Default)]
struct SunEffectsPass(Option<SunEffectsGpu>);
impl NativeScenePass for SunEffectsPass {
    fn initialize(&mut self, gpu: &NativeGpuHandles) {
        self.0 = Some(SunEffectsGpu::new(gpu.device.wgpu_device(), &gpu.queue));
    }
    fn reset(&mut self) {
        if let Some(gpu) = self.0.as_mut() {
            gpu.slot = 0;
            gpu.history_valid = false;
        }
    }
    fn record(
        &mut self,
        shared: &mut NativeRenderShared,
        _id: NativeViewId,
        view: &FrameCamera,
        context: &mut RenderContext,
        gpu: &NativeGpuHandles,
    ) {
        let Some(state) = self.0.as_mut() else {
            return;
        };
        draw_sun_effects(
            view,
            context,
            &shared.frame,
            state,
            &gpu.queue,
            &shared.uploaded,
        );
    }
}
pub(super) fn new_pass() -> Box<dyn NativeScenePass> {
    Box::new(SunEffectsPass::default())
}
