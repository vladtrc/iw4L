use frame::FrameState;
use net::NetState;
use render_frontend::prepare::scene::camera::SimCamera;

use crate::SessionState;

pub fn pre_update_campaign_and_master(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &mut SessionState,
) {
    if frame.in_match() {
        crate::campaign_reload::reload_campaign(frame, net, session);
    }
    crate::lifecycle::follow_master_match(frame, net, session);
}

pub fn pre_update_session_transitions(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &mut SessionState,
) {
    crate::lifecycle::run_session_transitions(frame, net, session);
}

pub fn pre_update_match_apply_and_load(
    frame: &mut FrameState,
    net: &NetState,
    audio: &audio::AudioState,
    sim_cam: &SimCamera,
    session: &mut SessionState,
) {
    if session.has_prepared_match_ready() {
        crate::match_apply::apply_prepared_match(frame, net, audio, sim_cam, session);
    }
    crate::match_load::approve_map_load(frame, session);
}

pub fn pre_update_stamp_loaded_zone(frame: &mut FrameState, session: &mut SessionState) {
    crate::lifecycle::stamp_loaded_zone(frame, session);
}

pub fn update_guard_local_input(
    frame: &FrameState,
    net: &mut NetState,
    session: &SessionState,
) {
    if frame.in_match() {
        crate::local_arm::guard_local_input_before_prediction(frame, net, session);
    }
}

pub fn update_admission(
    frame: &mut FrameState,
    net: &mut NetState,
    audio: &audio::AudioState,
    frontend: &render_frontend::RenderFrontendState,
    session: &mut SessionState,
) {
    if frame.in_match() {
        crate::admission::update_admission(frame, net, audio, frontend, session);
    }
}

pub fn update_join_local_on_class_select(
    frame: &FrameState,
    net: &mut NetState,
    session: &mut SessionState,
) {
    if frame.in_match() {
        crate::local_arm::join_local_on_class_select(frame, net, session);
    }
}

pub fn update_life_front_and_view_subject(
    frame: &mut FrameState,
    net: &NetState,
    session: &mut SessionState,
) {
    if frame.in_match() {
        crate::life_front::publish_life_front(frame, net, session);
    }
    crate::view_subject::publish_view_subject(frame, net);
}

pub fn update_arm_and_input_policy(
    frame: &mut FrameState,
    net: &mut NetState,
    session: &SessionState,
    sim_cam: &mut SimCamera,
) {
    if frame.in_match() {
        crate::local_arm::arm_local_from_presented(frame, net, session, sim_cam);
        crate::local_arm::apply_local_input_policy(frame, net, session);
    }
}

pub fn update_follow_round(frame: &FrameState, net: &NetState, session: &mut SessionState) {
    if frame.in_match() {
        crate::scope_control::follow_round(net, session);
    }
}

pub fn update_drive_class_select_screen(
    frame: &mut FrameState,
    net: &NetState,
    session: &mut SessionState,
) {
    crate::admission::drive_class_select_screen(frame, net, session);
}

pub fn update_sync_prediction_metrics(
    frame: &mut FrameState,
    net: &NetState,
    session: &mut SessionState,
) {
    if frame.in_match() {
        crate::local_arm::sync_prediction_metrics_to_probe(frame, net, session);
    }
}
