use bevy::prelude::{App, Commands, Res, Resource};
use frame::render_runtime::NativeRenderStartup;
use render_scene::NativeDevice;
use wgpu::*;

pub(super) const EFFECT_DEPTH_FORMAT: TextureFormat = TextureFormat::R32Float;
pub(super) const FAR_DEPTH: f64 = 1.0e7;

struct ExactFloatZGpu {
    _texture: Texture,
    view: TextureView,
    width: u32,
    height: u32,
    samples: u32,
}

#[derive(Resource)]
pub struct ExactFloatZResolve {
    pub resolved_frame: Option<u64>,
    pipelines: [FloatZPipeline; 2],
    target: Option<ExactFloatZGpu>,
    effect: Option<ExactFloatZGpu>,
    prepared: Option<PreparedFloatZBlit>,
}

struct PreparedFloatZBlit {
    source: TextureView,
    multisampled: bool,
    bind_group: wgpu::BindGroup,
}

struct FloatZPipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

impl FloatZPipeline {
    fn new(device: &wgpu::Device, multisampled: bool) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("floatz depth input"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: false },
                    view_dimension: TextureViewDimension::D2,
                    multisampled,
                },
                count: None,
            }],
        });
        let source = if multisampled {
            include_str!("floatz_msaa.wgsl")
        } else {
            include_str!("floatz.wgsl")
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("floatz resolve shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = gpu_core::pipeline::fullscreen_pipeline(
            device,
            "iw4_floatz_resolve",
            &layout,
            &shader,
            "vs_fullscreen",
            "fs_floatz",
            ColorTargetState {
                format: EFFECT_DEPTH_FORMAT,
                blend: None,
                write_mask: ColorWrites::RED,
            },
        );
        Self { layout, pipeline }
    }
}

fn init_pipeline(mut commands: Commands, device: Res<NativeDevice>) {
    commands.insert_resource(ExactFloatZResolve {
        prepared: None,
        pipelines: [
            FloatZPipeline::new(device.wgpu_device(), false),
            FloatZPipeline::new(device.wgpu_device(), true),
        ],
        target: None,
        effect: None,
        resolved_frame: None,
    });
}

pub(super) fn ensure_target(
    resolve: &mut ExactFloatZResolve,
    device: &wgpu::Device,
    width: u32,
    height: u32,
    samples: u32,
) -> Option<TextureView> {
    if width == 0 || height == 0 {
        return None;
    }
    for (slot, count, label) in [
        (&mut resolve.target, 1, "iw4_floatz"),
        (&mut resolve.effect, samples, "iw4_effect_depth"),
    ] {
        if slot
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height && t.samples == count)
        {
            continue;
        }
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: count,
            dimension: TextureDimension::D2,
            format: EFFECT_DEPTH_FORMAT,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::RENDER_ATTACHMENT
                | if count == 1 {
                    TextureUsages::COPY_SRC
                } else {
                    TextureUsages::empty()
                },
            view_formats: &[],
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        *slot = Some(ExactFloatZGpu {
            _texture: texture,
            view,
            width,
            height,
            samples: count,
        });
    }
    resolve.target.as_ref().map(|t| t.view.clone())
}

pub(super) fn prepare_blit(resolve: &mut ExactFloatZResolve, device: &wgpu::Device) {
    let Some(effect) = resolve.effect.as_ref() else {
        resolve.prepared = None;
        return;
    };
    let source = effect.view.clone();
    let multisampled = effect.samples > 1;
    if resolve
        .prepared
        .as_ref()
        .is_some_and(|p| p.source == source && p.multisampled == multisampled)
    {
        return;
    }
    let layout = &resolve.pipelines[usize::from(multisampled)].layout;
    let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("iw4_floatz_effect_depth"),
        layout,
        entries: &[BindGroupEntry {
            binding: 0,
            resource: BindingResource::TextureView(&source),
        }],
    });
    resolve.prepared = Some(PreparedFloatZBlit {
        source,
        multisampled,
        bind_group,
    });
}

pub(super) fn forget_blit(resolve: &mut ExactFloatZResolve) {
    resolve.prepared = None;
}

pub(super) fn resolve_depth(encoder: &mut CommandEncoder, resolve: &ExactFloatZResolve) -> bool {
    let (Some(target), Some(prepared)) = (resolve.target.as_ref(), resolve.prepared.as_ref())
    else {
        return false;
    };
    let pipeline = &resolve.pipelines[usize::from(prepared.multisampled)].pipeline;
    let attachments = [Some(RenderPassColorAttachment {
        view: &target.view,
        resolve_target: None,
        ops: Operations {
            load: LoadOp::Clear(Color::BLACK),
            store: StoreOp::Store,
        },
        depth_slice: None,
    })];
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("iw4_floatz_resolve"),
        color_attachments: &attachments,
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, Some(&prepared.bind_group), &[]);
    pass.draw(0..3, 0..1);
    true
}

pub(super) fn register(app: &mut App) {
    if let Some(render_app) = app.get_sub_app_mut(frame::render_runtime::NativeRenderApp) {
        render_app.add_systems(NativeRenderStartup, init_pipeline);
    }
}

impl ExactFloatZResolve {
    pub fn view(&self) -> Option<&TextureView> {
        self.target.as_ref().map(|t| &t.view)
    }
    pub(super) fn effect_view(&self) -> Option<&TextureView> {
        self.effect.as_ref().map(|t| &t.view)
    }
    pub(super) fn clear_effect_depth(&self, encoder: &mut CommandEncoder) {
        let Some(effect) = self.effect_view() else {
            return;
        };
        let attachments = [Some(RenderPassColorAttachment {
            view: effect,
            resolve_target: None,
            ops: Operations {
                load: LoadOp::Clear(Color {
                    r: FAR_DEPTH,
                    g: 0.,
                    b: 0.,
                    a: 0.,
                }),
                store: StoreOp::Store,
            },
            depth_slice: None,
        })];
        drop(encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("clear effect depth"),
            color_attachments: &attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_shaders_validate() {
        for source in [
            include_str!("floatz.wgsl"),
            include_str!("floatz_msaa.wgsl"),
        ] {
            let module = naga::front::wgsl::parse_str(source).expect("valid WGSL");
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .expect("valid shader module");
        }
    }
}
