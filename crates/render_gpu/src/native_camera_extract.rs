use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_transform::prelude::*;
use frame::render_runtime::NativeRenderEntity;
use frame::window::WindowRuntime;
use gpu_core::{present::SourceColour, wgpu::TextureFormat};
use render_scene::camera_state::{Camera, Camera2d, Camera3d};
use render_scene::{
    FrameViewTarget, NativeCamera, NativeMsaa, NativeSceneCamera, NativeSortedCamera,
    NativeSortedCameras, NativeView, ViewKind,
};
use std::collections::{HashMap, HashSet};

#[derive(Resource, Default)]
struct PreviousViews(HashSet<Entity>);

pub fn extract_native_cameras(main: &mut World, render: &mut World) {
    let previous = render
        .remove_resource::<PreviousViews>()
        .unwrap_or_default();
    let mut cameras = main.query::<(
        &NativeRenderEntity,
        &Camera,
        &GlobalTransform,
        Option<&Camera3d>,
        Has<Camera2d>,
        Option<&NativeMsaa>,
        Has<frame::DisplayEncodedCamera>,
    )>();
    let primary = main
        .get_resource::<WindowRuntime>()
        .map(|runtime| runtime.id);
    let mut next = HashSet::with_capacity(previous.0.len());
    for (entity, camera, transform, scene, overlay, msaa, encoded) in cameras.iter(main) {
        if !camera.is_active || scene.is_none() && !overlay {
            continue;
        }
        let (Some(rect), Some(size), Some(target_size)) = (
            camera.physical_viewport_rect(),
            camera.physical_viewport_size(),
            camera.physical_target_size(),
        ) else {
            continue;
        };
        if target_size.x == 0 || target_size.y == 0 || size.x == 0 || size.y == 0 {
            continue;
        }
        let entity = entity.id();
        next.insert(entity);
        let kind = if scene.is_some() {
            ViewKind::Scene
        } else {
            ViewKind::Overlay
        };
        let source = if encoded {
            SourceColour::Srgb
        } else {
            camera.source
        };
        let format = if camera.hdr {
            TextureFormat::Rgba16Float
        } else if source == SourceColour::Srgb {
            TextureFormat::Rgba8Unorm
        } else {
            TextureFormat::Rgba8UnormSrgb
        };
        let mut destination = render.entity_mut(entity);
        destination.insert((
            NativeCamera {
                kind,
                target: camera.target.normalize(primary),
                physical_target_size: Some(target_size),
                viewport: camera.viewport.as_ref().map(|viewport| {
                    [
                        viewport.physical_position.x,
                        viewport.physical_position.y,
                        viewport.physical_size.x,
                        viewport.physical_size.y,
                    ]
                }),
                order: camera.order,
                output_mode: camera.output_mode,
                clear_color: camera.clear_color,
                sorted_camera_index_for_target: 0,
                usage: camera.usage,
            },
            NativeView {
                clip_from_world: camera.clip_from_view() * transform.to_matrix().inverse(),
                target_format: format,
                viewport: UVec4::new(rect.min.x, rect.min.y, size.x, size.y),
                source,
            },
            msaa.copied().unwrap_or_default(),
        ));
        if let Some(scene) = scene {
            destination.insert(NativeSceneCamera {
                depth_clear: scene.depth_clear,
            });
        } else {
            destination.remove::<NativeSceneCamera>();
        }
    }
    for entity in previous.0.difference(&next) {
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
    render.insert_resource(PreviousViews(next));
}

pub fn sort_native_cameras(
    mut sorted: ResMut<NativeSortedCameras>,
    mut cameras: Query<(Entity, &mut NativeCamera)>,
) {
    sorted.0.clear();
    sorted
        .0
        .extend(cameras.iter().map(|(entity, camera)| NativeSortedCamera {
            entity,
            order: camera.order,
            target: camera.target.clone(),
            output_mode: camera.output_mode,
        }));
    sorted.0.sort_by(|a, b| {
        (a.order, &a.target, a.entity.to_bits()).cmp(&(b.order, &b.target, b.entity.to_bits()))
    });
    let mut counts = HashMap::new();
    for view in &sorted.0 {
        let index = view.target.as_ref().map_or(0, |target| {
            let count = counts.entry(target).or_insert(0);
            let index = *count;
            *count += 1;
            index
        });
        cameras
            .get_mut(view.entity)
            .expect("native camera")
            .1
            .sorted_camera_index_for_target = index;
    }
}
