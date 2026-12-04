//! Native scaled render target and fullscreen presentation. The camera bridge
//! only publishes a view of the texture to the current camera implementation.
use frame::window::WindowRuntime;
use gpu_core::colour::Rgba;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_math::prelude::*;
use bevy_utils::default;
use frame::NativeViewPasses;
use frame::render_runtime::{NativeFrameDriver, NativeRenderApp, NativeRenderEntity};
use gpu_core::wgpu as rr;
use gpu_core::{
    blit::Blitter,
    texture::{NativeTexture, TextureHandle, TextureUpload},
};
use render_scene::FrameViewTarget as ViewTarget;
use render_scene::NativeRenderContext as RenderContext;
use render_scene::NativeViewQuery;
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
struct ScaledTarget(Option<ScaledFrame>);

#[derive(Resource, Default)]
struct ExtractedScaledTarget {
    texture: Option<TextureHandle>,
    present: Option<Entity>,
}

pub(crate) fn register(app: &mut App) {
    app.init_resource::<ScaledTarget>()
        .add_systems(Update, sync_render_resolution);
    if let Some(render_app) = app.get_sub_app_mut(NativeRenderApp) {
        render_app.init_resource::<ExtractedScaledTarget>();
        render_app
            .world_mut()
            .resource_mut::<NativeFrameDriver>()
            .transfer_scaled_target = Some(extract_scaled_target);
        render_app
            .world_mut()
            .resource_mut::<NativeViewPasses>()
            .scaled_background = Some(|world| {
            world
                .run_system_cached(present_scaled_target)
                .expect("native scaled background");
        });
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

#[derive(SystemParam)]
struct ScaledPresentation<'w, 's> {
    commands: Commands<'w, 's>,
    presents: Query<'w, 's, Entity, With<PresentCamera>>,
    manual: Option<ResMut<'w, NativeTextureViews>>,
    device: Option<Res<'w, NativeDevice>>,
    queue: Option<Res<'w, NativeQueue>>,
    scaled: ResMut<'w, ScaledTarget>,
}

impl ScaledPresentation<'_, '_> {
    fn clear(&mut self) {
        if self.scaled.0.take().is_some() {
            if let Some(manual) = self.manual.as_deref_mut() {
                manual.remove(&TARGET);
            }
            for entity in self.presents.iter() {
                self.commands.entity(entity).despawn();
            }
        }
    }

    fn ensure(&mut self, size: UVec2, logical_height: f32) -> Option<bool> {
        let device = self.device.as_deref()?;
        let queue = self.queue.as_deref()?;
        let manual = self.manual.as_deref_mut()?;
        let limit = device.wgpu_device().limits().max_texture_dimension_2d;
        if size.x > limit || size.y > limit {
            return None;
        }
        let scale = size.y as f32 / logical_height.max(1.0);
        if let Some(current) = &mut self.scaled.0
            && current.size == size
            && current.texture.belongs_to(device.wgpu_device())
        {
            if let Some(view) = manual.get_mut(&TARGET) {
                view.scale_factor = scale;
            }
            return Some(false);
        }
        let texture = target_texture(device, queue, size);
        manual.insert(
            TARGET,
            NativeTextureView {
                view: texture.view.clone(),
                size,
                scale_factor: scale,
                format: rr::TextureFormat::Rgba8UnormSrgb,
            },
        );
        self.scaled.0 = Some(ScaledFrame { size, texture });
        if self.presents.is_empty() {
            self.commands.spawn((
                PresentCamera,
                Camera2d,
                frame::UiCamera,
                Camera {
                    order: 1,
                    clear_color: ClearColorConfig::Custom(Rgba::BLACK),
                    ..default()
                },
            ));
        }
        Some(true)
    }
}

fn sync_render_resolution(
    settings: Option<Res<frame::GameSettings>>,
    windows: Option<Res<WindowRuntime>>,
    mut lenses: Query<(&mut Camera, &mut Projection), With<FpvLens>>,
    mut presentation: ScaledPresentation,
) {
    let want = match (settings, windows.as_deref().map(|runtime| &runtime.window)) {
        (Some(settings), Some(window)) => scaled_size(
            &settings,
            UVec2::new(window.physical_width(), window.physical_height()),
        )
        .map(|size| (size, window.height())),
        _ => None,
    };
    let changed = want
        .filter(|_| !lenses.is_empty())
        .and_then(|(size, height)| presentation.ensure(size, height));
    let Some(changed) = changed else {
        presentation.clear();
        for (mut camera, mut projection) in &mut lenses {
            if !matches!(camera.target, RenderTarget::Window) {
                camera.target = RenderTarget::Window;
                camera.output_mode = CameraOutputMode::default();
                projection.set_changed();
            }
        }
        return;
    };
    for (mut camera, mut projection) in &mut lenses {
        if changed
            || !matches!(camera.target, RenderTarget::TextureView(handle) if handle == TARGET)
        {
            camera.target = RenderTarget::TextureView(TARGET);
            camera.output_mode = opaque_output();
            projection.set_changed();
        }
    }
}

fn extract_scaled_target(main: &mut World, render: &mut World) {
    let mut out = render.resource_mut::<ExtractedScaledTarget>();
    let mut cameras = main.query_filtered::<&NativeRenderEntity, With<PresentCamera>>();
    let scaled = main.resource::<ScaledTarget>();
    out.texture = scaled.0.as_ref().map(|frame| frame.texture.clone());
    out.present = cameras.iter(main).next().map(|entity| entity.id());
}

fn present_scaled_target(
    view: NativeViewQuery<&ViewTarget>,
    scaled: Res<ExtractedScaledTarget>,
    device: Res<NativeDevice>,
    mut render: RenderContext,
    mut blitter: Local<Option<Blitter>>,
) {
    if scaled.present != Some(view.entity()) {
        return;
    }
    let Some(texture) = &scaled.texture else {
        return;
    };
    let Some(target) = view.into_inner() else {
        return;
    };
    let device = device.wgpu_device();
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(Blitter::new(device));
    }
    let attachment = target.get_unsampled_color_attachment();
    blitter
        .as_mut()
        .expect("native presentation")
        .record_display(
            render.command_encoder(),
            texture,
            attachment.view,
            target.main_texture_format(),
        );
}
