use crate::contracts::camera_state::{
    Camera, NormalizedRenderTarget, Projection, RenderTargetInfo,
};

/// Update a camera's projection from explicit target metadata, without a world
/// or scheduler. The caller supplies whether the lens was edited.
pub fn publish_projection(
    camera: &mut Camera,
    projection: &mut Projection,
    target: NormalizedRenderTarget,
    info: Option<RenderTargetInfo>,
    dirty: bool,
) -> (bool, bool) {
    let Some(info) = info else {
        let changed = camera.computed.target_info.take().is_some();
        return (changed, false);
    };
    let viewport_size = camera
        .viewport
        .as_ref()
        .map(|viewport| viewport.physical_size);
    let old = camera.computed.target_info.as_ref();
    let changed = old.is_none_or(|old| {
        old.physical_size != info.physical_size || old.scale_factor != info.scale_factor
    });
    if !changed && !dirty && camera.computed.old_viewport_size == viewport_size {
        return (false, false);
    }
    let scale_ratio = old
        .map(|old| info.scale_factor / old.scale_factor)
        .unwrap_or(1.0);
    if let Some(viewport) = camera.viewport.as_mut() {
        if matches!(target, NormalizedRenderTarget::Window(_)) && scale_ratio != 1.0 {
            viewport.physical_position =
                (viewport.physical_position.as_vec2() * scale_ratio).as_uvec2();
            viewport.physical_size = (viewport.physical_size.as_vec2() * scale_ratio).as_uvec2();
        }
        viewport.clamp_to_size(info.physical_size);
    }
    camera.computed.target_info = Some(info);
    let mut lens_changed = false;
    if let Some(size) = camera
        .logical_viewport_size()
        .filter(|size| size.x > 0.0 && size.y > 0.0)
    {
        projection.update(size.x, size.y);
        lens_changed = true;
        camera.computed.clip_from_view = projection.get_clip_from_view();
    }
    camera.computed.old_viewport_size = camera
        .viewport
        .as_ref()
        .map(|viewport| viewport.physical_size);
    (true, lens_changed)
}
