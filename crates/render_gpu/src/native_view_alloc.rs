use crate::native_outputs::FrameOutputs;
use bevy::prelude::*;
use gpu_core::present::SourceColour;
use gpu_core::{
    view_target::{ViewTargetKey, ViewTargetStorage},
    wgpu,
};
use render_scene::NativeDevice;
use render_scene::camera_state::{
    ClearColor, ClearColorConfig, NormalizedRenderTarget, gpu_clear_color,
};
use render_scene::{FrameViewTarget, NativeCamera, NativeMsaa, NativeView};
use std::{collections::HashMap, sync::Arc};

type TargetId = (Option<NormalizedRenderTarget>, ViewTargetKey, SourceColour);

#[derive(Default, Resource)]
pub struct NativeViewAllocations(HashMap<TargetId, Arc<ViewTargetStorage>>);

pub fn prepare_native_view_targets(
    mut commands: Commands,
    global_clear: Res<ClearColor>,
    device: Res<NativeDevice>,
    mut allocations: ResMut<NativeViewAllocations>,
    cameras: Query<(Entity, &NativeCamera, &NativeView, &NativeMsaa)>,
    outputs: Res<FrameOutputs>,
) {
    let mut old = std::mem::take(&mut allocations.0);
    let mut next = HashMap::with_capacity(old.len());
    for (entity, camera, view, msaa) in &cameras {
        let Some(size) = camera.physical_target_size.filter(|s| s.x > 0 && s.y > 0) else {
            commands.entity(entity).try_remove::<FrameViewTarget>();
            continue;
        };
        let has_output = camera
            .target
            .as_ref()
            .is_some_and(|target| outputs.contains_key(target));
        if !has_output && !matches!(camera.clear_color, ClearColorConfig::None) {
            commands.entity(entity).try_remove::<FrameViewTarget>();
            continue;
        }
        let clear = match camera.clear_color {
            ClearColorConfig::Default => Some(global_clear.0),
            ClearColorConfig::Custom(color) => Some(color),
            ClearColorConfig::None => None,
        };
        let clear = clear.map(|color| gpu_clear_color(color, view.source));
        let key = ViewTargetKey {
            width: size.x,
            height: size.y,
            format: view.target_format,
            usage: camera.usage,
            samples: msaa.samples(),
        };
        let id = (camera.target.clone(), key, view.source);
        let storage = next.entry(id.clone()).or_insert_with(|| {
            old.remove(&id)
                .filter(|storage| storage.matches(device.wgpu_device(), key))
                .unwrap_or_else(|| ViewTargetStorage::new(device.wgpu_device(), key))
        });
        commands
            .entity(entity)
            .insert(FrameViewTarget(storage.view(clear)));
    }
    allocations.0 = next;
}
