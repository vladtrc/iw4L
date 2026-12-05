use crate::camera_state::{ClearColor, ClearColorConfig, NormalizedRenderTarget, gpu_clear_color};
use crate::native_outputs::FrameOutputs;
use crate::{
    FrameViewTarget,
    native_camera::{NativeCamera, NativeMsaa, NativeView},
};
use gpu_core::present::SourceColour;
use gpu_core::view_target::{ViewTargetKey, ViewTargetStorage};
use gpu_core::wgpu;
use std::{collections::HashMap, sync::Arc};

type TargetId = (Option<NormalizedRenderTarget>, ViewTargetKey, SourceColour);

#[derive(Default)]
pub struct NativeViewAllocations(HashMap<TargetId, Arc<ViewTargetStorage>>);

pub fn prepare_native_view_targets<'a, Id>(
    global_clear: &ClearColor,
    device: &wgpu::Device,
    allocations: &mut NativeViewAllocations,
    cameras: impl IntoIterator<Item = (Id, &'a NativeCamera, &'a NativeView, &'a NativeMsaa)>,
    outputs: &FrameOutputs,
) -> Vec<(Id, Option<FrameViewTarget>)> {
    let mut updates = Vec::new();
    let mut old = std::mem::take(&mut allocations.0);
    let mut next = HashMap::with_capacity(old.len());
    for (entity, camera, view, msaa) in cameras {
        let Some(size) = camera.physical_target_size.filter(|s| s.x > 0 && s.y > 0) else {
            updates.push((entity, None));
            continue;
        };
        let has_output = camera
            .target
            .as_ref()
            .is_some_and(|target| outputs.contains_key(target));
        if !has_output && !matches!(camera.clear_color, ClearColorConfig::None) {
            updates.push((entity, None));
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
                .filter(|storage| storage.matches(device, key))
                .unwrap_or_else(|| ViewTargetStorage::new(device, key))
        });
        updates.push((entity, Some(FrameViewTarget(Arc::new(storage.view(clear))))));
    }
    allocations.0 = next;
    updates
}
