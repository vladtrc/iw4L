use frame::FrameState;

use crate::NetState;
use crate::authority::runtime as auth;
use crate::client::frame_census as census;
use crate::client::presentation::entities;
use crate::client::presentation::entity_event_dispatch as ev;
use crate::client::presentation::projectiles;
use crate::client::runtime as client;
use crate::observe;
use crate::signon;
use crate::transport::master;

// --- PreUpdate ---

pub fn pre_update_begin(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_preupdate_edge::<0>();
    census::begin_update_census(&mut net.update_phase_census);
    client::advance_cls_realtime(&mut net.client_realtime, &frame.time_real);
}

pub fn pre_update_arm_prediction(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() || !frame.in_match() {
        return;
    }
    client::arm_listen_prediction(frame, net);
}

pub fn pre_update_match_boundary(frame: &mut FrameState, net: &mut NetState) {
    master::step_master_preupdate(frame, net);
    signon::drive_match_boundary(net);
}

pub fn pre_update_edge_1(frame: &FrameState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_preupdate_edge::<1>();
}

pub fn pre_update_receive(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() || !frame.in_match() {
        return;
    }
    client::receive_ticks(net);
}

pub fn pre_update_signon(frame: &mut FrameState, net: &mut NetState) {
    if !frame.role.runs_client() {
        return;
    }
    signon::drive_client_admission_facts(frame, net);
    if frame.in_match() {
        signon::drive_map_loaded(frame, net);
        client::select_timeline(frame, net);
    }
    signon::drive_signon(frame, net);
    census::stamp_preupdate_edge::<2>();
}

// --- FixedUpdate ---

pub fn fixed_begin_and_advance(frame: &FrameState, net: &mut NetState) {
    if !auth::authority_should_tick(frame, net) {
        return;
    }
    auth::begin_fixed_span(net);
    auth::stamp_authority_edge::<0>();
    if frame.in_match() {
        auth::advance_authority_clock(net);
    }
    master::step_master_fixed_advance(net);
    auth::stamp_authority_edge::<1>();
}

pub fn fixed_step_and_fanout(frame: &mut FrameState, net: &mut NetState) {
    if !auth::authority_should_tick(frame, net) {
        return;
    }
    let live = frame.in_match();
    let dedicated = frame.role == frame::RuntimeRole::Dedicated;
    if live {
        auth::ingress_authority(frame, net);
    }
    auth::stamp_authority_edge::<2>();
    if live {
        auth::gather_authority_input(frame, net);
    }
    auth::stamp_authority_edge::<3>();
    if live {
        auth::step_authority(frame, net);
    }
    auth::stamp_authority_edge::<4>();
    if live {
        auth::publish_server_tick(net);
    }
    master::step_master_fixed_snapshot(frame, net);
    auth::stamp_authority_edge::<5>();
    if live {
        if dedicated {
            entities::sync_authority_entities(net);
        }
        auth::fanout_loopback(frame, net);
    }
}

pub fn fixed_bookkeeping(frame: &FrameState, net: &mut NetState) {
    if !auth::authority_should_tick(frame, net) {
        return;
    }
    auth::stamp_authority_edge::<6>();
    if frame.in_match() {
        auth::apply_connection_faults(net);
        auth::retire_departed_peers(net);
        auth::authority_bookkeeping(net);
    }
    auth::stamp_authority_edge::<7>();
}

// --- Update ---

pub fn update_reconcile_begin(frame: &FrameState, net: &mut NetState) {
    observe::latch_ingress_queue(net);
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<2>();
    if frame.in_match() {
        client::reconcile_prediction(frame, net);
        entities::sync_client_entities(net);
        client::flush_bootstrap_applied(net);
    }
}

pub fn update_reconcile_events(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() || !frame.in_match() {
        return;
    }
    projectiles::expire_predicted_projectiles(&frame.time, &mut net.centity_slots);
    client::replay_client_prediction(net);
    client::advance_cg_frame_clock(frame, net);
    ev::dispatch_entity_events(frame, net);
}

pub fn update_input(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() {
        return;
    }
    if frame.in_match() {
        client::enforce_client_work_limits(net);
    }
    census::stamp_client_edge::<3>();
    if frame.in_match() {
        client::apply_weapon_switch_requests(net);
        client::sample_client_input(frame, net);
    }
}

pub fn update_edge_4(frame: &FrameState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<4>();
}

pub fn update_predict(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() || !frame.in_match() {
        return;
    }
    client::predict_local_move(frame, net);
    ev::dispatch_owner_events(frame, net);
    client::publish_accepted_impacts(net);
}

pub fn update_send(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<5>();
    census::begin_present_census(&mut net.update_phase_census);
    if frame.in_match() {
        client::send_pending_commands(net);
    }
    census::stamp_client_edge::<6>();
}

pub fn update_publish_presented(frame: &FrameState, net: &mut NetState) {
    if !frame.role.runs_client() || !frame.in_match() {
        return;
    }
    client::publish_presented(frame, net);
}

pub fn update_edge_7(frame: &FrameState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<7>();
}

pub fn update_edge_8(frame: &FrameState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<8>();
}

pub fn update_edge_9(frame: &FrameState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<9>();
}

pub fn update_diag(frame: &FrameState, net: &mut NetState) {
    if frame.role.runs_client() {
        census::publish_present_census(&net.update_phase_census);
    }
    observe::emit_feel(net, frame.role.runs_client());
    observe::emit_remote(net, frame.role.runs_client());
    master::step_master_diag(net);
}

pub fn update_edge_10(frame: &FrameState) {
    if !frame.role.runs_client() {
        return;
    }
    census::stamp_client_edge::<10>();
}
