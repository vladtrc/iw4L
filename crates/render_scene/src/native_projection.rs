use crate::NativeTextureViews;
use crate::camera_state::{
    Camera, CameraUpdateSystems, ClearColor, NormalizedRenderTarget, Projection, RenderTargetInfo,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;

use frame::window::WindowRuntime;

pub fn register_native_projection(app: &mut App) {
    app.init_resource::<NativeTextureViews>()
        .init_resource::<ClearColor>()
        .add_systems(
            PostStartup,
            update_native_projection.in_set(CameraUpdateSystems),
        )
        .add_systems(
            PostUpdate,
            update_native_projection.in_set(CameraUpdateSystems),
        );
}

/// Recompute the main-world projection only when the target or lens changes.
/// Rendering consumes the published matrix and never reaches into this state.
fn update_native_projection(
    windows: Option<Res<WindowRuntime>>,
    manual: Res<NativeTextureViews>,
    mut cameras: Query<(&mut Camera, &mut Projection)>,
) {
    let primary = windows.as_ref().map(|runtime| runtime.id);
    for (mut camera, mut projection) in &mut cameras {
        let Some(target) = camera.target.normalize(primary) else {
            camera.computed.target_info = None;
            continue;
        };
        let info = match target {
            NormalizedRenderTarget::Window(id) => windows
                .as_ref()
                .filter(|runtime| runtime.id == id)
                .map(|runtime| RenderTargetInfo {
                    physical_size: runtime.window.physical_size(),
                    scale_factor: runtime.window.resolution.scale_factor(),
                }),
            NormalizedRenderTarget::TextureView(handle) => {
                manual.get(&handle).map(|view| RenderTargetInfo {
                    physical_size: view.size,
                    scale_factor: view.scale_factor,
                })
            }
            NormalizedRenderTarget::None { width, height } => Some(RenderTargetInfo {
                physical_size: UVec2::new(width, height),
                scale_factor: 1.0,
            }),
        };
        let Some(info) = info else {
            camera.computed.target_info = None;
            continue;
        };
        let viewport_size = camera
            .viewport
            .as_ref()
            .map(|viewport| viewport.physical_size);
        let old = camera.computed.target_info.as_ref();
        let changed = old.is_none_or(|old| {
            old.physical_size != info.physical_size || old.scale_factor != info.scale_factor
        });
        if !changed
            && !camera.is_added()
            && !projection.is_changed()
            && camera.computed.old_viewport_size == viewport_size
        {
            continue;
        }
        let scale_ratio = old
            .map(|old| info.scale_factor / old.scale_factor)
            .unwrap_or(1.0);
        if let Some(viewport) = camera.viewport.as_mut() {
            if matches!(target, NormalizedRenderTarget::Window(_)) && scale_ratio != 1.0 {
                viewport.physical_position =
                    (viewport.physical_position.as_vec2() * scale_ratio).as_uvec2();
                viewport.physical_size =
                    (viewport.physical_size.as_vec2() * scale_ratio).as_uvec2();
            }
            viewport.clamp_to_size(info.physical_size);
        }
        camera.computed.target_info = Some(info);
        if let Some(size) = camera
            .logical_viewport_size()
            .filter(|size| size.x > 0.0 && size.y > 0.0)
        {
            projection.update(size.x, size.y);
            camera.computed.clip_from_view = projection.get_clip_from_view();
        }
        camera.computed.old_viewport_size = camera
            .viewport
            .as_ref()
            .map(|viewport| viewport.physical_size);
    }
}
