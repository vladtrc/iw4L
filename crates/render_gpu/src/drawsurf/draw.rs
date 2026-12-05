use super::{NativeRenderShared, NativeScenePasses};
use render_contracts::device::NativeGpuHandles;

pub(crate) fn new_drawsurf_passes() -> NativeScenePasses {
    NativeScenePasses {
        scene: Some(super::colour_submit::new_pass()),
        geometry_diagnostic: super::geometry_diagnostic::geometry_diagnostic_enabled()
            .then(super::geometry_diagnostic::new_pass),
        sun: Some(super::sun_effects::new_pass()),
        effects: Some(super::postfx::new_pass()),
        hud: Some(super::iw_tess::new_pass()),
    }
}
pub(crate) fn initialize_drawsurf(shared: &mut NativeRenderShared, gpu: &NativeGpuHandles) {
    shared.floatz = Some(super::floatz::new_resolve(&gpu.device));
}
pub(crate) fn prepare_drawsurf_assets(
    shared: &mut NativeRenderShared,
    passes: &mut NativeScenePasses,
) {
    if let Some(scene) = passes.scene.as_mut() {
        scene.prepare_assets(shared);
    }
}
pub(crate) fn prepare_drawsurf_frame(
    shared: &mut NativeRenderShared,
    views: &render_contracts::native_camera::NativeFrameViews,
    tiles: &mut super::ModelLightingTileUploads,
    passes: &mut NativeScenePasses,
    gpu: &NativeGpuHandles,
    pending: &mut gpu_core::commands::CommandBatch,
) {
    super::gpu_resources::prepare_uploaded_image_registry(
        &gpu.device,
        Some(&shared.image_handles),
        &mut shared.uploaded,
    );
    if let Some(scene) = passes.scene.as_mut() {
        scene.upload(shared, gpu, pending);
    }
    tiles.upload(&gpu.device, &gpu.queue);
    if let Some(hud) = passes.hud.as_mut() {
        hud.prepare(shared, views, gpu);
    }
    if let Some(diagnostic) = passes.geometry_diagnostic.as_mut() {
        diagnostic.prepare(shared, views, gpu);
    }
    if let Some(effects) = passes.effects.as_mut() {
        effects.prepare(shared, views, gpu);
    }
    if let Some(scene) = passes.scene.as_mut() {
        scene.prepare(shared, views, gpu);
    }
}
pub(crate) fn retire_drawsurf_frame(
    passes: &mut NativeScenePasses,
    queue: &render_contracts::NativeQueue,
) {
    if let Some(scene) = passes.scene.as_mut() {
        scene.retire(queue);
    }
}
