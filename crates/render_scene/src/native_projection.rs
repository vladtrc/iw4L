use crate::NativeTextureViews;
use crate::camera_state::{
    Camera, CameraUpdateSystems, ClearColor, NormalizedRenderTarget, Projection, RenderTargetInfo,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use glam::UVec2;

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
        let dirty = camera.is_added() || projection.is_changed();
        let (camera_changed, lens_changed) = publish_projection(
            camera.bypass_change_detection(),
            projection.bypass_change_detection(),
            target,
            info,
            dirty,
        );
        if camera_changed {
            camera.set_changed();
        }
        if lens_changed {
            projection.set_changed();
        }
    }
}

pub use render_contracts::publish_projection;
