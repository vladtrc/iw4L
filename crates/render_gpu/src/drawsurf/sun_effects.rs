use crate::drawsurf::scene_depth::SceneDepthTexture;
use bevy_app::prelude::App;
use bevy_ecs::prelude::{Commands, Res, ResMut, Resource};
use frame::NativeViewPasses;
use frame::render_runtime::NativeRenderApp;
use render_frame::SunEffectsFrame;
use render_scene::FrameViewTarget as ViewTarget;
use render_scene::NativeRenderContext as RenderContext;
use render_scene::NativeView;
use render_scene::NativeViewQuery;
use render_scene::{NativeDevice, NativeQueue};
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

struct HistoryTarget {
    _texture: Texture,
    view: TextureView,
}

struct WhiteTarget {
    _texture: Texture,
    view: TextureView,
}

#[derive(Resource)]
struct SunEffectsGpu {
    layout: BindGroupLayout,
    params: Buffer,
    sampler: Sampler,
    white: WhiteTarget,
    history: [HistoryTarget; 2],
    slot: u32,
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
    gpu_core::pipeline::fullscreen_pipeline(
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

fn history_target(device: &Device, label: &'static str) -> HistoryTarget {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba16Float,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&TextureViewDescriptor::default());
    HistoryTarget {
        _texture: texture,
        view,
    }
}

fn white_target(device: &Device, queue: &Queue) -> WhiteTarget {
    let texture = device.create_texture(&TextureDescriptor {
        label: Some("iw4_sun_white"),
        size: Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: TextureFormat::Rgba8Unorm,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        texture.as_image_copy(),
        &[255, 255, 255, 255],
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(256),
            rows_per_image: Some(1),
        },
        Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let view = texture.create_view(&TextureViewDescriptor::default());
    WhiteTarget {
        _texture: texture,
        view,
    }
}

fn init_sun_effects(mut commands: Commands, device: Res<NativeDevice>, queue: Res<NativeQueue>) {
    commands.insert_resource(SunEffectsGpu::new(device.wgpu_device(), &queue));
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

fn draw_sun_effects(
    view: NativeViewQuery<(&ViewTarget, &NativeView, &SceneDepthTexture)>,
    frame: Res<super::PublishedRenderFrame>,
    gpu: Option<ResMut<SunEffectsGpu>>,
    queue: Res<NativeQueue>,
    uploaded: Res<RuntimeUploadedImageRegistry>,
    mut context: RenderContext,
) {
    let Some(mut gpu) = gpu else {
        return;
    };
    let Some(def) = frame.world().sun_effects else {
        return;
    };
    let Some(sun) = frame.sun_effects else {
        return;
    };
    let [history_pipe, sprite_pipe, flare_pipe, blind_pipe] = &gpu.pipelines;
    let Some((target, extracted, depth)) = view.into_inner() else {
        return;
    };
    if extracted.viewport.z == 0 || extracted.viewport.w == 0 {
        return;
    }
    let colour_ok = target.main_texture_format() == TextureFormat::Rgba8Unorm;
    let write = gpu.slot as usize;
    let read = 1 - write;
    queue.write_buffer(&gpu.params, 0, bytemuck::bytes_of(&pack_params(&sun)));
    let device = context.render_device().clone();
    let encoder = context.command_encoder();
    let history_bind = bind_sun(
        &gpu,
        device.wgpu_device(),
        depth.view(),
        &gpu.history[read].view,
        &gpu.white.view,
        &gpu.white.view,
    );
    {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("iw4_sun_history"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &gpu.history[write].view,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(history_pipe);
        pass.set_bind_group(0, &history_bind, &[]);
        pass.draw(0..3, 0..1);
    }

    let in_front = sun.view_dot > 0.0 && !sun.behind_camera;
    if colour_ok
        && let (Some(color), true) = (
            uploaded_view(&uploaded, def.sprite_image),
            in_front && sun.sprite_size > 0.0,
        )
    {
        let bind = bind_sun(
            &gpu,
            device.wgpu_device(),
            depth.view(),
            &gpu.history[write].view,
            color,
            &gpu.white.view,
        );
        let attachments = [Some(target.get_unsampled_color_attachment())];
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("iw4_sun_sprite"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(sprite_pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..6, 0..1);
    }

    if colour_ok
        && let (Some(color), true) = (
            uploaded_view(&uploaded, def.flare_image),
            in_front && sun.flare_alpha > 1e-4 && sun.flare_size > 0.0,
        )
    {
        let bind = bind_sun(
            &gpu,
            device.wgpu_device(),
            depth.view(),
            &gpu.history[write].view,
            color,
            &gpu.white.view,
        );
        let attachments = [Some(target.get_unsampled_color_attachment())];
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("iw4_sun_flare"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(flare_pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..6, 0..1);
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
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("iw4_sun_blind"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: post.destination,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
                depth_slice: None,
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(blind_pipe);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
    gpu.slot = 1 - gpu.slot;
}

pub(super) fn register(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(NativeRenderApp) else {
        return;
    };
    render_app
        .world_mut()
        .resource_mut::<NativeViewPasses>()
        .sun = Some(|world| {
        world
            .run_system_cached(draw_sun_effects)
            .expect("native sun pass");
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a native GPU adapter"]
    fn native_sun_pipelines_create() {
        let instance = Instance::new(InstanceDescriptor::new_without_display_handle());
        let adapter = futures_lite::future::block_on(
            instance.request_adapter(&RequestAdapterOptions::default()),
        )
        .expect("GPU adapter");
        let (device, queue) =
            futures_lite::future::block_on(adapter.request_device(&DeviceDescriptor::default()))
                .expect("GPU device");
        let scope = device.push_error_scope(ErrorFilter::Validation);
        let gpu = SunEffectsGpu::new(&device, &queue);
        assert_eq!(gpu.pipelines.len(), 4);
        let error = futures_lite::future::block_on(scope.pop());
        assert!(error.is_none(), "{error:?}");
    }
}

pub(super) fn initialize(world: &mut bevy_ecs::prelude::World) {
    world
        .run_system_cached(init_sun_effects)
        .expect("native init sun effects");
}
