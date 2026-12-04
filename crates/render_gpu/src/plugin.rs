use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

pub struct RenderGpuPlugin;

impl Plugin for RenderGpuPlugin {
    fn build(&self, app: &mut App) {
        let skin = crate::SkinSupport::default();
        app.insert_resource(skin.clone());
        match crate::SamplerTable::captured_2026_08_11() {
            Ok(table) => {
                let adapted = table.host_adapted_rows();
                if !adapted.is_empty() {
                    diag::info!(
                        World,
                        "drawsurf sampler host adaptation: {} of 24 table rows lift mip filter to linear for anisotropy (rows={adapted:?})",
                        adapted.len()
                    );
                }
                app.insert_resource(table);
            }
            Err(cause) => diag::warn!(World, "drawsurf sampler profile: cause={cause:?}"),
        }
        crate::register_native_views(app);
        crate::drawsurf::register_drawsurf_render(app);
        crate::drawsurf::scope::register(app);
        app.init_resource::<crate::GpuSubmitReady>()
            .init_resource::<crate::ColourWorkingSet>();
        let Some(render_app) = app.get_sub_app_mut(frame::render_runtime::NativeRenderApp) else {
            return;
        };
        render_app
            .insert_resource(skin)
            .init_resource::<crate::GpuSubmitReady>()
            .init_resource::<crate::ColourWorkingSet>()
            .init_resource::<crate::WorldPipelineWarmup>();
    }
}
