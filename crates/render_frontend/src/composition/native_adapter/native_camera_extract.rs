use frame::FrameState;
use frame::pose::WorldPose;
use render_frontend::scene::{RenderSceneState, VIEW_ID_SCENE};
use render_gpu::contracts::native_camera::{FrameCamera, NativeFrameViews};
use render_gpu::contracts::{NativeSceneCamera, ViewKind};

pub fn extract_native_cameras(
    frame: &FrameState,
    scene: &RenderSceneState,
    views: &mut NativeFrameViews,
) {
    let primary = frame.window.as_ref().map(|runtime| runtime.id);
    views.clear();
    if let Some(cam) = scene.active_camera.get()
        && let Some((native_camera, native_view)) = render_gpu::contracts::prepare_camera_submission(
            &cam.camera,
            cam.lens_world_pose,
            ViewKind::Scene,
            primary,
            cam.display_encoded,
        )
    {
        views.insert(
            VIEW_ID_SCENE,
            FrameCamera {
                camera: native_camera,
                view: native_view,
                msaa: cam.msaa.0,
                scene: Some(NativeSceneCamera {
                    depth_clear: cam.camera3d.depth_clear,
                }),
                target: None,
                depth: None,
            },
        );
    }
    for (id, slot) in scene.cameras.overlay_slots() {
        let Some(slot) = slot else {
            continue;
        };
        let kind = if slot.camera3d.is_some() {
            ViewKind::Scene
        } else {
            ViewKind::Overlay
        };
        let Some((native_camera, native_view)) = render_gpu::contracts::prepare_camera_submission(
            &slot.camera,
            WorldPose::IDENTITY,
            kind,
            primary,
            slot.display_encoded,
        ) else {
            continue;
        };
        views.insert(
            id,
            FrameCamera {
                camera: native_camera,
                view: native_view,
                msaa: slot.msaa.0,
                scene: slot.camera3d.map(|scene| NativeSceneCamera {
                    depth_clear: scene.depth_clear,
                }),
                target: None,
                depth: None,
            },
        );
    }
}
