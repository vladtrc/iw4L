use crate::scene::NativeTextureViews;
use crate::scene::camera_state::{Camera, NormalizedRenderTarget, Projection, RenderTargetInfo};
use glam::UVec2;

use frame::window::WindowRuntime;

fn update_camera_projection(
    camera: &mut Camera,
    projection: &mut Projection,
    primary: Option<frame::window::NativeWindowId>,
    windows: Option<&WindowRuntime>,
    manual: &NativeTextureViews,
) {
    let Some(target) = camera.target.normalize(primary) else {
        camera.computed.target_info = None;
        return;
    };
    let info = match target {
        NormalizedRenderTarget::Window(id) => {
            windows
                .filter(|runtime| runtime.id == id)
                .map(|runtime| RenderTargetInfo {
                    physical_size: runtime.window.physical_size(),
                    scale_factor: runtime.window.resolution.scale_factor(),
                })
        }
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
    let _ = publish_projection(camera, projection, target, info, true);
}

#[derive(Default)]
pub struct ProjectionRuntime;

impl ProjectionRuntime {
    pub fn publish(
        &mut self,
        frame: &mut frame::FrameState,
        scene: &mut crate::scene::RenderSceneState,
    ) {
        let windows = frame.window.as_ref();
        let primary = windows.map(|runtime| runtime.id);
        let manual = &scene.texture_views;
        let mut listener_pose = None;
        if let Some(cam) = scene.active_camera.0.as_mut() {
            cam.recompute_world_pose();
            listener_pose = Some(cam.host_pose);
            update_camera_projection(
                &mut cam.camera,
                &mut cam.projection,
                primary,
                windows,
                manual,
            );
        }
        frame.audio_listener_pose.0 = listener_pose;
        for slot in scene.cameras.overlay_slots_mut() {
            if let Some(slot) = slot.as_mut() {
                update_camera_projection(
                    &mut slot.camera,
                    &mut slot.projection,
                    primary,
                    windows,
                    manual,
                );
            }
        }
    }
}

pub use render_gpu::contracts::publish_projection;
