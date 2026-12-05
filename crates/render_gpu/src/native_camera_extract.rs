use bevy_ecs::prelude::*;
use frame::pose::WorldPose;
use frame::render_runtime::NativeRenderEntity;
use frame::window::WindowRuntime;
use render_contracts::native_camera::{FrameCamera, OrderedCamera, order_cameras};
use render_scene::camera_state::{Camera, Camera2d, Camera3d};
use render_scene::{
    FrameViewTarget, NativeCamera, NativeMsaa, NativeSceneCamera, NativeView, ViewKind,
};
use std::collections::HashMap;

pub fn extract_native_cameras(
    main: &mut World,
    render: &mut World,
    views: &mut HashMap<Entity, FrameCamera>,
) {
    let mut cameras = main.query::<(
        &NativeRenderEntity,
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
    let mut next = HashMap::with_capacity(views.len());
    for (entity, camera, transform, scene, overlay, msaa, encoded) in cameras.iter(main) {
        let kind = if scene.is_some() {
            ViewKind::Scene
        } else if overlay {
            ViewKind::Overlay
        } else {
            continue;
        };
        let Some((native_camera, native_view)) =
            render_scene::prepare_camera_submission(camera, *transform, kind, primary, encoded)
        else {
            continue;
        };
        let entity = entity.id();
        let scene = scene.map(|scene| NativeSceneCamera {
            depth_clear: scene.depth_clear,
        });
        let msaa = msaa.copied().unwrap_or_default();
        next.insert(
            entity,
            FrameCamera {
                camera: native_camera,
                view: native_view,
                msaa,
                scene,
                target: None,
            },
        );
        let mut destination = render.entity_mut(entity);
        destination.insert((native_camera, native_view, msaa));
        if let Some(scene) = scene {
            destination.insert(scene);
        } else {
            destination.remove::<NativeSceneCamera>();
        }
    }
    for entity in views.keys().filter(|entity| !next.contains_key(entity)) {
        if let Ok(mut view) = render.get_entity_mut(*entity) {
            view.remove::<(
                NativeCamera,
                NativeView,
                NativeSceneCamera,
                NativeMsaa,
                FrameViewTarget,
            )>();
        }
    }
    *views = next;
}

pub fn sort_native_cameras(
    world: &mut World,
    views: &mut HashMap<Entity, FrameCamera>,
    sorted: &mut Vec<OrderedCamera<Entity>>,
) {
    sorted.clear();
    sorted.extend(views.iter().map(|(&id, view)| OrderedCamera {
        id,
        order: view.camera.order,
        target: view.camera.target,
        output_mode: view.camera.output_mode,
        target_index: 0,
    }));
    order_cameras(sorted, |entity| entity.to_bits());
    for view in sorted {
        views
            .get_mut(&view.id)
            .expect("native camera")
            .camera
            .sorted_camera_index_for_target = view.target_index;
        world
            .get_mut::<NativeCamera>(view.id)
            .expect("native camera adapter")
            .sorted_camera_index_for_target = view.target_index;
    }
}
