use frame::FrameState;
use net::NetState;
use render_scene::RenderSceneState;

use crate::UiState;
use crate::launch_report::publish_gap_hud;

pub fn pre_update_menu_load(
    frame: &mut FrameState,
    scene: &mut RenderSceneState,
    session: &mut session::SessionState,
    ui: &mut UiState,
) {
    crate::menu_load::run_menu_load(frame, scene, session, ui);
}

pub fn update_class_availability(
    frame: &mut FrameState,
    net: &NetState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    crate::classes::equip_txn::run_class_availability(frame, net, session, ui);
}

pub fn update_class_equip(
    frame: &FrameState,
    net: &mut NetState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    crate::classes::equip_txn::run_class_equip(frame, net, session, ui);
}

pub fn update_gap_hud(
    frame: &FrameState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    publish_gap_hud(frame, ui);
    crate::gap_hud::update_gap_ui(frame, session, ui);
}

pub fn update_warm_class_select_icons(
    scene: &RenderSceneState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    crate::classes::icons::warm_class_select_icons(scene, session, ui);
}

pub fn update_menu_stores(
    frame: &mut FrameState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    crate::menu::run_menu_stores(frame, session, ui);
}
