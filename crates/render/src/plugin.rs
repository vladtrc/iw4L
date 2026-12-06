use frame::FrameState;
use render_frontend::RenderFrontendState;

use crate::RenderState;

pub fn update_overhead_posed_players(
    frame: &FrameState,
    anim: &render_anim::RenderAnimState,
    net: &net::NetState,
    hud: &mut hud::HudState,
) {
    if !frame.in_match() {
        return;
    }
    let slots = &net.centity_slots;
    let destination = &mut hud.overhead_names;
    destination.by_entity.retain(|id, _| slots.contains_id(*id));
    for state in destination.by_entity.values_mut() {
        state.head = None;
    }
    for player in anim.posed_player_frame.iter() {
        let Some(entity) = slots.entity_for_number(player.entnum) else {
            continue;
        };
        let state = destination.by_entity.entry(entity).or_default();
        state.head = Some(match player.head {
            render_anim::PosedPlayerHead::Exact(world) => {
                hud::OverheadPosedHead::ExactWorld(world.to_array())
            }
            render_anim::PosedPlayerHead::NoDObjOrHead => hud::OverheadPosedHead::NoDObjOrHead,
        });
    }
}

pub fn update_overhead_posed_models(
    frame: &FrameState,
    anim: &render_anim::RenderAnimState,
    hud: &mut hud::HudState,
) {
    if !frame.in_match() {
        return;
    }
    hud.overhead_posed_models
        .replace(anim.script_model_dobj_frame.iter());
}

pub(crate) fn transfer_products(
    frontend: &mut RenderFrontendState,
    render_state: &mut RenderState,
    render: &mut render_gpu::NativeRenderShared,
) {
    extract_gpu_load_progress(frontend, render_state, render);
    crate::extract::extract_exact_colour(render_state, render);
    crate::extract::extract_image_handles(frontend, render);
    crate::extract::extract_postfx(frontend, render_state, render);
    if render_gpu::geometry_diagnostic_enabled() {
        crate::extract::extract_geometry(frontend, render);
    }
}

fn extract_gpu_load_progress(
    frontend: &mut RenderFrontendState,
    render_state: &mut RenderState,
    render: &render_gpu::NativeRenderShared,
) {
    let working_set = &render.working_set;
    let warmup = &render.warmup;
    let skin_failure = &render.skin_failure;
    let present_ack = &render.present_ack;
    use render_frontend::prepare::scene::world_gpu::OverlayWarmup;

    render_state.colour_working_set = *working_set;
    let progress = &mut frontend.gpu_load_progress;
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
