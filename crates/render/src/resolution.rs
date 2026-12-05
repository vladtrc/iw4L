//! Native scaled render target and fullscreen presentation. The camera bridge
//! only publishes a view of the texture to the current camera implementation.
use frame::window::WindowRuntime;
use gpu_core::colour::Rgba;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::render_runtime::{
    NativeFrameLayer, NativeLayerFrame, NativeLayerTransfer, NativeRenderRegistration, NativeViewId, native_view_id,
};
use glam::prelude::*;
use gpu_core::wgpu as rr;
use gpu_core::{
    blit::Blitter,
    texture::{NativeTexture, TextureHandle, TextureUpload},
};
use render_scene::FrameViewTarget as ViewTarget;
use render_scene::camera_state::{
    Camera, Camera2d, CameraOutputMode, ClearColorConfig, ManualTextureViewHandle, Projection,
    RenderTarget,
};
use render_scene::{FpvLens, NativeTextureView, NativeTextureViews};
use render_scene::{NativeDevice, NativeQueue};

const TARGET: ManualTextureViewHandle = ManualTextureViewHandle(0x4957_344C);

#[derive(Component)]
struct PresentCamera;

struct ScaledFrame {
    size: UVec2,
    texture: TextureHandle,
}

#[derive(Resource, Default)]
struct ScaledTargetSnapshot(Option<TextureHandle>);

#[derive(Resource)]
struct ResolutionRegistration;

#[derive(Default)]
pub struct ResolutionRuntime {
    enabled: bool,
    scaled: Option<ScaledFrame>,
}

#[derive(Default)]
struct ExtractedScaledTarget {
    texture: Option<TextureHandle>,
    present: Option<NativeViewId>,
    blitter: Option<Blitter>,
}

pub(crate) fn register(app: &mut App) {
    app.init_resource::<ScaledTargetSnapshot>()
        .insert_resource(ResolutionRegistration);
    if let Some(render_app) = NativeRenderRegistration::get(app.world_mut()) {
        render_app.set_scaled_background(ExtractedScaledTarget::default());
    }
}

fn scaled_size(settings: &frame::GameSettings, window: UVec2) -> Option<UVec2> {
    let rows = settings.resolution.height;
    if !settings.fullscreen || rows == 0 || window.y == 0 || rows >= window.y {
        return None;
    }
    let columns =
        (u64::from(window.x) * u64::from(rows) + u64::from(window.y) / 2) / u64::from(window.y);
    Some(UVec2::new(u32::try_from(columns).ok()?.max(1), rows))
}

fn target_texture(device: &NativeDevice, queue: &NativeQueue, size: UVec2) -> TextureHandle {
    NativeTexture::upload(
        device.wgpu_device(),
        queue,
        TextureUpload {
            descriptor: rr::TextureDescriptor {
                label: Some("native scaled frame"),
                size: rr::Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                format: rr::TextureFormat::Rgba8UnormSrgb,
                dimension: rr::TextureDimension::D2,
                mip_level_count: 1,
                sample_count: 1,
                usage: rr::TextureUsages::RENDER_ATTACHMENT
                    | rr::TextureUsages::TEXTURE_BINDING
                    | rr::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
            data: None,
            data_order: Default::default(),
            view: None,
            sampler: None,
            retain_cpu: false,
        },
    )
}

/// Preserve the alpha of the opaque cleared presentation target.
fn opaque_output() -> CameraOutputMode {
    CameraOutputMode::Write {
        blend_state: Some(rr::BlendState {
            color: rr::BlendComponent::REPLACE,
            alpha: rr::BlendComponent {
                src_factor: rr::BlendFactor::Zero,
                dst_factor: rr::BlendFactor::One,
                operation: rr::BlendOperation::Add,
            },
        }),
        clear_color: ClearColorConfig::Custom(Rgba::BLACK),
    }
}

impl ResolutionRuntime {
    pub fn take(world: &mut World) -> Self {
        Self {
            enabled: world.remove_resource::<ResolutionRegistration>().is_some(),
            scaled: None,
        }
    }

    fn clear(&mut self, world: &mut World) {
        if self.scaled.take().is_none() {
            return;
        }
        if let Some(mut manual) = world.get_resource_mut::<NativeTextureViews>() {
            manual.remove(&TARGET);
        }
        world.resource_mut::<ScaledTargetSnapshot>().0 = None;
        let mut query = world.query_filtered::<Entity, With<PresentCamera>>();
        let present: Vec<_> = query.iter(world).collect();
        for entity in present {
            world.despawn(entity);
        }
    }

    fn ensure(&mut self, world: &mut World, size: UVec2, logical_height: f32) -> Option<bool> {
        let device = world.get_resource::<NativeDevice>()?.clone();
        let queue = world.get_resource::<NativeQueue>()?.clone();
        let mut manual = world.get_resource_mut::<NativeTextureViews>()?;
        let limit = device.wgpu_device().limits().max_texture_dimension_2d;
        if size.x > limit || size.y > limit {
            return None;
        }
        let scale = size.y as f32 / logical_height.max(1.0);
        if let Some(current) = &self.scaled
            && current.size == size
            && current.texture.belongs_to(device.wgpu_device())
        {
            if let Some(view) = manual.get_mut(&TARGET) {
                view.scale_factor = scale;
            }
            return Some(false);
        }
        let texture = target_texture(&device, &queue, size);
        manual.insert(
            TARGET,
            NativeTextureView {
                view: texture.view.clone(),
                size,
                scale_factor: scale,
                format: rr::TextureFormat::Rgba8UnormSrgb,
            },
        );
        world.resource_mut::<ScaledTargetSnapshot>().0 = Some(texture.clone());
        self.scaled = Some(ScaledFrame { size, texture });
        let mut presents = world.query_filtered::<Entity, With<PresentCamera>>();
        if presents.iter(world).next().is_none() {
            world.spawn((
                PresentCamera,
                Camera2d,
                frame::UiCamera,
                Camera(render_scene::camera_state::CameraState {
                    order: 1,
                    clear_color: ClearColorConfig::Custom(Rgba::BLACK),
                    ..Default::default()
                }),
            ));
        }
        Some(true)
    }

    pub fn update(&mut self, world: &mut World) {
        if !self.enabled {
            return;
        }
        let settings = world.get_resource::<frame::GameSettings>();
        let window = world.get_resource::<WindowRuntime>().map(|runtime| &runtime.window);
        let want = match (settings, window) {
            (Some(settings), Some(window)) => scaled_size(settings, window.physical_size())
                .map(|size| (size, window.height())),
            _ => None,
        };
        let mut lenses = world.query_filtered::<(&mut Camera, &mut Projection), With<FpvLens>>();
        let changed = want
            .filter(|_| lenses.iter(world).next().is_some())
            .and_then(|(size, height)| self.ensure(world, size, height));
        let Some(changed) = changed else {
            self.clear(world);
            for (mut camera, mut projection) in lenses.iter_mut(world) {
                if !matches!(camera.target, RenderTarget::Window) {
                    camera.target = RenderTarget::Window;
                    camera.output_mode = CameraOutputMode::default();
                    projection.set_changed();
                }
            }
            return;
        };
        for (mut camera, mut projection) in lenses.iter_mut(world) {
            if changed
                || !matches!(camera.target, RenderTarget::TextureView(handle) if handle == TARGET)
            {
                camera.target = RenderTarget::TextureView(TARGET);
                camera.output_mode = opaque_output();
                projection.set_changed();
            }
        }
    }
}

impl NativeLayerTransfer for ExtractedScaledTarget {
    fn transfer(&mut self, main: &mut World) {
        let mut cameras = main.query_filtered::<Entity, (With<PresentCamera>, With<Camera>)>();
        let scaled = main.resource::<ScaledTargetSnapshot>();
        self.texture = scaled.0.clone();
        self.present = cameras.iter(main).next().map(native_view_id);
    }
}
impl NativeFrameLayer for ExtractedScaledTarget {
    fn record(&mut self, frame: NativeLayerFrame<'_>) -> Option<rr::CommandEncoder> {
        if self.present != Some(frame.id) {
            return None;
        }
        let texture = self.texture.as_ref()?;
        Some(record_scaled_target(
            frame.target,
            texture,
            frame.device.wgpu_device(),
            &mut self.blitter,
        ))
    }
}

fn record_scaled_target(
    target: &ViewTarget,
    texture: &TextureHandle,
    device: &rr::Device,
    blitter: &mut Option<Blitter>,
) -> rr::CommandEncoder {
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(Blitter::new(device));
    }
    let attachment = target.get_unsampled_color_attachment();
    let mut encoder = device.create_command_encoder(&rr::CommandEncoderDescriptor {
        label: Some("native scaled background"),
    });
    blitter
        .as_mut()
        .expect("native presentation")
        .record_display(
            &mut encoder,
            texture,
            attachment.view,
            target.main_texture_format(),
        );
    encoder
}
