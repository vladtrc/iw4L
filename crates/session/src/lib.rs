mod admission;
mod atlas;
mod campaign_reload;
mod match_load;
pub use atlas::replace_clip as prepare_scene_collision;
pub use match_load::LoadTaskRuntime;
pub mod readiness;
pub use net::LocalAccount;
pub use readiness::SessionReadinessPolicy;
pub mod content_manifest;
pub mod life_front;
pub mod lifecycle;
pub mod loadout;
pub mod local_arm;
pub mod match_apply;
pub mod startup;
pub mod state;
pub mod view_subject;
mod weapon_content;
pub use weapon_content::{ClassWeaponAdmission, PreparedSimWeapons};

pub use content_manifest::{
    AuthorityWeaponProfile, ManifestFact, ManifestGap, RuntimeRuleset, SessionContentManifest,
    SessionManifestError, SessionWeaponId, SessionWeaponManifestRow,
};

pub use lifecycle::{
    LiveWorldIdentity, RetirementRuntime, SessionSwapRequest, SessionSwapResult, SessionSwapTarget,
    TeardownRequest,
};
pub use loadout::{
    AuthoritativeClassProjection, ClassRow, perk_catalog_id, project_class, resolve_class_weapon,
    resolve_editor_class_weapon,
};
pub use local_arm::{
    arm_local_from_presented, join_local_on_class_select, sync_prediction_metrics_to_probe,
};
pub use match_apply::{apply_prepared_match, install_script_model_id, sim_clip_map};
pub use startup::{PendingConsoleLines, StartupCommands};
pub use state::{MatchRenderHandoff, SessionState, StagedMatchInstall};

mod scope_control;
pub use scope_control::{ScopeControl, resolve_scope};

pub use match_apply::{
    CampaignSimulationOptions, PreparedSimulation, SimulationOptions, prepare_campaign_simulation,
    prepare_simulation,
};

use frame::FrameState;
use net::NetState;
use render_frontend::prepare::scene::camera::SimCamera;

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

pub fn update_guard_local_input(frame: &FrameState, net: &mut NetState, session: &SessionState) {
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
