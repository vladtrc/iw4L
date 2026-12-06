pub mod diag;
mod extract;
pub mod native_adapter;
mod resolution;
pub mod state;

pub use extract::RenderProductRuntime;
pub use native_adapter::{NativeCaptureRequests, RenderTransfer};
pub use resolution::{ExtractedScaledTarget, ResolutionRuntime};
pub use state::RenderState;

pub use render_gpu::RgbaFrame;
pub use render_gpu::exit_clip_mode;

pub use render_frontend::presentation_anim::capture_film_frame;

use frame::FrameState;

pub fn update_overhead_posed_players(
    frame: &FrameState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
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
            render_frontend::presentation_anim::PosedPlayerHead::Exact(world) => {
                hud::OverheadPosedHead::ExactWorld(world.to_array())
            }
            render_frontend::presentation_anim::PosedPlayerHead::NoDObjOrHead => hud::OverheadPosedHead::NoDObjOrHead,
        });
    }
}

pub fn update_overhead_posed_models(
    frame: &FrameState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    hud: &mut hud::HudState,
) {
    if !frame.in_match() {
        return;
    }
    hud.overhead_posed_models
        .replace(anim.script_model_dobj_frame.iter());
}
