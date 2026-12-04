//! Native scaled render target and fullscreen presentation. The camera bridge
//! only publishes a view of the texture to the current camera implementation.

use bevy::camera::{CameraOutputMode, CameraUpdateSystems, ManualTextureViewHandle, RenderTarget};
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::render::{
    Extract, ExtractSchedule, RenderApp, render_resource as rr,
    renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
    sync_world::RenderEntity,
    texture::{ManualTextureView, ManualTextureViews},
    view::ViewTarget,
};
use bevy::window::{PrimaryWindow, WindowRef};
use frame::{NativeOverlayView, NativeViewStage};
use gpu_core::{
    blit::Blitter,
    texture::{NativeTexture, TextureHandle, TextureUpload},
};
use render_scene::FpvLens;

const TARGET: ManualTextureViewHandle = ManualTextureViewHandle(0x4957_344C);

#[derive(Component)]
struct PresentCamera;

struct ScaledFrame {
    size: UVec2,
    texture: TextureHandle,
    logical_scale: f32,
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
        .add_systems(Update, sync_render_resolution)
        .add_systems(
            PostUpdate,
            apply_scaled_logical_size.after(CameraUpdateSystems),
        );
    if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
        render_app
            .init_resource::<ExtractedScaledTarget>()
            .add_systems(ExtractSchedule, extract_scaled_target)
            .add_systems(
                NativeOverlayView,
                present_scaled_target.in_set(NativeViewStage::Background),
            );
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

fn target_texture(device: &RenderDevice, queue: &RenderQueue, size: UVec2) -> TextureHandle {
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
        clear_color: ClearColorConfig::Custom(Color::BLACK),
    }
}

#[derive(SystemParam)]
struct ScaledPresentation<'w, 's> {
    commands: Commands<'w, 's>,
    presents: Query<'w, 's, Entity, With<PresentCamera>>,
    manual: Option<ResMut<'w, ManualTextureViews>>,
    device: Option<Res<'w, RenderDevice>>,
    queue: Option<Res<'w, RenderQueue>>,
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
            current.logical_scale = scale;
            return Some(false);
        }
        let texture = target_texture(device, queue, size);
        manual.insert(
            TARGET,
            ManualTextureView::with_default_format(texture.view.clone().into(), size),
        );
        self.scaled.0 = Some(ScaledFrame {
            size,
            texture,
            logical_scale: scale,
        });
        if self.presents.is_empty() {
            self.commands.spawn((
                PresentCamera,
                Camera2d,
                frame::UiCamera,
                Camera {
                    order: 1,
                    clear_color: ClearColorConfig::Custom(Color::BLACK),
                    ..default()
                },
            ));
        }
        Some(true)
    }
}

fn sync_render_resolution(
    settings: Option<Res<frame::GameSettings>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    mut lenses: Query<(&mut Camera, &mut RenderTarget, &mut Projection), With<FpvLens>>,
    mut presentation: ScaledPresentation,
) {
    let want = match (settings, windows.single()) {
        (Some(settings), Ok(window)) => scaled_size(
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
        for (mut camera, mut target, mut projection) in &mut lenses {
            if !matches!(*target, RenderTarget::Window(WindowRef::Primary)) {
                *target = RenderTarget::Window(WindowRef::Primary);
                camera.output_mode = CameraOutputMode::default();
                projection.set_changed();
            }
        }
        return;
    };
    for (mut camera, mut target, mut projection) in &mut lenses {
        if changed || !matches!(*target, RenderTarget::TextureView(handle) if handle == TARGET) {
            *target = RenderTarget::TextureView(TARGET);
            camera.output_mode = opaque_output();
            projection.set_changed();
        }
    }
}

// The current manual-view adapter assumes scale 1.0. Keep the lens's logical
// coordinates at window size for CPU HUD projection until that adapter is removed.
fn apply_scaled_logical_size(
    scaled: Res<ScaledTarget>,
    mut lenses: Query<(&mut Camera, &RenderTarget), With<FpvLens>>,
) {
    let Some(scaled) = &scaled.0 else {
        return;
    };
    for (mut camera, target) in &mut lenses {
        if matches!(*target, RenderTarget::TextureView(handle) if handle == TARGET)
            && let Some(info) = camera.computed.target_info.as_mut()
            && info.scale_factor != scaled.logical_scale
        {
            info.scale_factor = scaled.logical_scale;
        }
    }
}

fn extract_scaled_target(
    scaled: Extract<Res<ScaledTarget>>,
    cameras: Extract<Query<&RenderEntity, With<PresentCamera>>>,
    mut out: ResMut<ExtractedScaledTarget>,
) {
    out.texture = scaled.0.as_ref().map(|frame| frame.texture.clone());
    out.present = cameras.iter().next().map(|entity| entity.id());
}

fn present_scaled_target(
    view: ViewQuery<&ViewTarget>,
    scaled: Res<ExtractedScaledTarget>,
    device: Res<RenderDevice>,
    mut render: RenderContext,
    mut blitter: Local<Option<Blitter>>,
) {
    if scaled.present != Some(view.entity()) {
        return;
    }
    let Some(texture) = &scaled.texture else {
        return;
    };
    let target = view.into_inner();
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
