use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::configure_render_sets;
use net::ClientSet;

use crate::diag::capture::CaptureQueue;
use crate::diag::render_frame_diag::register_render_frame_diag;

pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<frame::ExitRequests>();
        configure_render_sets(app);
        app.add_plugins((
            render_anim::RenderAnimPlugin,
            render_fx::RenderFxPlugin,
        ));
        render_scene::register_scene(app);
        app.add_plugins((
            render_frontend::RenderPreparePlugin,
            render_frontend::RenderAdaptersPlugin,
            render_frontend::RenderAssemblePlugin,
        ));
        crate::native_adapter::register_gpu(app.world_mut());
        app.init_resource::<crate::native_adapter::PublishedRenderFrame>()
        .add_systems(
            Update,
            (
                publish_overhead_posed_players.in_set(frame::InMatch),
                publish_overhead_posed_models.in_set(frame::InMatch),
            )
                .after(frame::WorkerCmdSet::ModelPose)
                .in_set(hud::OverheadPosedPlayerFramePublished)
                .in_set(ClientSet::Present),
        );

        crate::diag::acceptance::register_acceptance_systems(app);
        register_render_frame_diag(app.world_mut());
        crate::resolution::register(app);
        app.init_resource::<CaptureQueue>();
        crate::native_adapter::register_products_transfer(app.world_mut(), transfer_products);
    }
}

fn transfer_products(main: &mut World, render: &mut render_gpu::NativeRenderShared) {
    extract_gpu_load_progress(main, render);
    crate::extract::extract_exact_colour(main, render);
    crate::extract::extract_image_handles(main, render);
    crate::extract::extract_postfx(main, render);
    if render_gpu::geometry_diagnostic_enabled() {
        crate::extract::extract_geometry(main, render);
    }
}

fn extract_gpu_load_progress(main_world: &mut World, render: &render_gpu::NativeRenderShared) {
    let working_set = &render.working_set;
    let warmup = &render.warmup;
    let skin_failure = &render.skin_failure;
    let present_ack = &render.present_ack;
    use render_frontend::prepare::scene::world_gpu::{GpuLoadProgress, OverlayWarmup};

    **main_world.resource_mut::<crate::native_adapter::ColourWorkingSet>() = *working_set;
    let Some(mut progress) = main_world.get_resource_mut::<GpuLoadProgress>() else {
        return;
    };
    progress.skin_failure = skin_failure.reason;
    progress.presented_at = present_ack.at;
    progress.waiting_n = warmup.total.saturating_sub(warmup.ready);
    progress.pipeline_n = warmup.total;
    progress.warmup = OverlayWarmup {
        initialized: warmup.initialized,
        total: warmup.total,
        ready: warmup.ready,
    };
    progress.working_hits = working_set.hits;
    progress.working_not_ready = working_set.pipeline_not_ready;
}

fn publish_overhead_posed_players(
    source: Res<render_anim::PosedPlayerFrame>,
    slots: Res<net::CEntitySlots>,
    mut destination: Query<&mut hud::OverheadNameState>,
) {
    for mut state in &mut destination {
        state.head = None;
    }
    for player in source.iter() {
        let Some(entity) = slots.entity_for_number(player.entnum) else {
            continue;
        };
        let Ok(mut state) = destination.get_mut(entity) else {
            continue;
        };
        state.head = Some(match player.head {
            render_anim::PosedPlayerHead::Exact(world) => {
                hud::OverheadPosedHead::ExactWorld(world.to_array())
            }
            render_anim::PosedPlayerHead::NoDObjOrHead => hud::OverheadPosedHead::NoDObjOrHead,
        });
    }
}

fn publish_overhead_posed_models(
    source: Res<render_anim::ScriptModelDObjFrame>,
    mut destination: Option<ResMut<hud::OverheadPosedModelFrame>>,
) {
    if let Some(destination) = destination.as_mut() {
        destination.replace(source.iter());
    }
}
