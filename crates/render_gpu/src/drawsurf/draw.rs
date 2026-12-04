use bevy::prelude::*;
use frame::render_runtime::{NativeRender, NativeRenderApp, NativeRenderStage};

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ExactColourDrawSet;

pub(crate) fn register_drawsurf_render(app: &mut App) {
    let Some(render_app) = app.get_sub_app_mut(NativeRenderApp) else {
        diag::warn!(
            World,
            "drawsurf: NativeRenderApp missing — exact Colour execution cannot be extracted"
        );
        return;
    };

    render_app
        .init_resource::<super::colour_submit::FocusedOwnerSubmitState>()
        .init_resource::<super::gpu_resources::ExtractedRuntimeImageHandles>()
        .init_resource::<super::gpu_resources::RuntimeUploadedImageRegistry>()
        .add_systems(
            NativeRender,
            super::gpu_resources::prepare_uploaded_image_registry
                .in_set(NativeRenderStage::PrepareResources),
        );
    render_app.add_systems(
        NativeRender,
        super::scene_depth::prepare_scene_depth.in_set(NativeRenderStage::PrepareResources),
    );
    super::colour_submit::register(app);
    super::sun_effects::register(app);
    super::postfx::register(app);
    super::iw_tess::register(app);
    super::model_lighting_tiles::register(app);
    super::geometry_diagnostic::register(app);
}
