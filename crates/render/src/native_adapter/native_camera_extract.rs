use bevy_ecs::prelude::*;
use frame::pose::WorldPose;
use frame::render_runtime::native_view_id;
use frame::window::WindowRuntime;
use render_contracts::native_camera::{FrameCamera, NativeFrameViews};
use render_contracts::{NativeSceneCamera, ViewKind};
use render_scene::NativeMsaa;
use render_scene::camera_state::{Camera, Camera2d, Camera3d};

pub fn extract_native_cameras(main: &mut World, views: &mut NativeFrameViews) {
    let mut cameras = main.query::<(
        Entity,
        &Camera,
        &WorldPose,
        Option<&Camera3d>,
        Has<Camera2d>,
        Option<&NativeMsaa>,
        Has<frame::DisplayEncodedCamera>,
    )>();
    let primary = main
        .get_resource::<WindowRuntime>()
        .map(|runtime| runtime.id);
    views.clear();
    for (entity, camera, transform, scene, overlay, msaa, encoded) in cameras.iter(main) {
        let kind = if scene.is_some() {
            ViewKind::Scene
        } else if overlay {
            ViewKind::Overlay
        } else {
            continue;
        };
        let Some((native_camera, native_view)) = render_contracts::prepare_camera_submission(
            camera,
            transform.0,
            kind,
            primary,
            encoded,
        ) else {
            continue;
        };
        let id = native_view_id(entity);
        let scene = scene.map(|scene| NativeSceneCamera {
            depth_clear: scene.depth_clear,
        });
        let msaa = msaa.copied().unwrap_or_default().0;
        views.insert(
            id,
            FrameCamera {
                camera: native_camera,
                view: native_view,
                msaa,
                scene,
                target: None,
                depth: None,
            },
        );
    }
}
