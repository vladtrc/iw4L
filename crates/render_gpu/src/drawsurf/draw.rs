use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::render_runtime::NativeRenderRegistration;

pub(crate) fn register_drawsurf_render(app: &mut App) {
    let Some(render_app) = NativeRenderRegistration::get(app) else {
        diag::warn!(
            World,
            "drawsurf: NativeRenderRegistration missing — exact Colour execution cannot be extracted"
        );
        return;
    };

    render_app
        .init_resource::<super::colour_submit::FocusedOwnerSubmitState>()
        .init_resource::<super::gpu_resources::ExtractedRuntimeImageHandles>()
        .init_resource::<super::gpu_resources::RuntimeUploadedImageRegistry>()
        .insert_resource(DrawsurfInstalled);
    super::colour_submit::register(app);
    super::sun_effects::register(app);
    super::postfx::register(app);
    super::iw_tess::register(app);
    super::model_lighting_tiles::register(app);
    super::geometry_diagnostic::register(app);
}

#[derive(Resource)]
struct DrawsurfInstalled;

pub(crate) fn initialize_drawsurf(world: &mut World) {
    if !world.contains_resource::<DrawsurfInstalled>() {
        return;
    }
    super::floatz::initialize(world);
    super::sun_effects::initialize(world);
    super::shellshock_screen::initialize(world);
    super::iw_tess::initialize(world);
    if super::geometry_diagnostic::geometry_diagnostic_enabled() {
        super::geometry_diagnostic::initialize(world);
    }
}

pub(crate) fn prepare_drawsurf_assets(world: &mut World) {
    if world.contains_resource::<DrawsurfInstalled>() {
        super::colour_submit::prepare_assets(world);
    }
}

pub(crate) fn prepare_drawsurf_frame(world: &mut World) {
    if !world.contains_resource::<DrawsurfInstalled>() {
        return;
    }
    world
        .run_system_cached(super::gpu_resources::prepare_uploaded_image_registry)
        .expect("native image registry");
    world
        .run_system_cached(super::scene_depth::prepare_scene_depth)
        .expect("native depth targets");
    super::colour_submit::upload_geometry(world);
    super::model_lighting_tiles::prepare_frame(world);
    super::iw_tess::prepare_frame(world);
    if super::geometry_diagnostic::geometry_diagnostic_enabled() {
        super::geometry_diagnostic::prepare_frame(world);
    }
    super::postfx::prepare_frame(world);
    super::colour_submit::prepare_scene(world);
}

pub(crate) fn retire_drawsurf_frame(world: &mut World) {
    if world.contains_resource::<DrawsurfInstalled>() {
        super::colour_submit::retire_frame(world);
    }
}

pub(crate) fn transfer_drawsurf(main: &World, render: &mut World) {
    if !render.contains_resource::<DrawsurfInstalled>() {
        return;
    }
    super::scope::apply_scope_transitions(main, render);
    super::iw_tess::extract_iw_tess(main, render);
}
