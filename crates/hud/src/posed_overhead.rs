use frame::FrameState;

pub fn update_overhead_posed_players(
    frame: &FrameState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    net: &net::NetState,
    hud: &mut crate::HudState,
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
                crate::OverheadPosedHead::ExactWorld(world.to_array())
            }
            render_frontend::presentation_anim::PosedPlayerHead::NoDObjOrHead => {
                crate::OverheadPosedHead::NoDObjOrHead
            }
        });
    }
}

pub fn update_overhead_posed_models(
    frame: &FrameState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    hud: &mut crate::HudState,
) {
    if !frame.in_match() {
        return;
    }
    hud.overhead_posed_models
        .replace(anim.script_model_dobj_frame.iter());
}
