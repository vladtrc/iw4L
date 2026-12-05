use crate::NativeTextureViews;
use crate::camera_state::{
    Camera, ClearColor, NormalizedRenderTarget, Projection, RenderTargetInfo,
};
use bevy_ecs::prelude::*;
use glam::UVec2;

use frame::window::WindowRuntime;

pub fn register_native_projection(world: &mut World) {
    world.init_resource::<NativeTextureViews>();
    world.init_resource::<ClearColor>();
}

#[derive(Default)]
pub struct ProjectionRuntime {
    cameras: Option<QueryState<(&'static mut Camera, &'static mut Projection)>>,
}

impl ProjectionRuntime {
    pub fn publish(&mut self, world: &mut World) {
        let Some(manual) = world.get_resource::<NativeTextureViews>().cloned() else {
            return;
        };
        let windows = world.get_resource::<WindowRuntime>().cloned();
        let cameras = self.cameras.get_or_insert_with(|| world.query());
        let primary = windows.as_ref().map(|runtime| runtime.id);
        for (mut camera, mut projection) in cameras.iter_mut(world) {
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
}

pub use render_contracts::publish_projection;
