pub const FONT_LICENSE: &str = include_str!("../assets/OFL-OpenMono.txt");
pub mod barracks;
pub mod classes;
mod community_servers;
pub mod frontend;
mod gap_hud;
mod launch_report;
mod layers {
    pub use frame::{UiDraw, UiLayer, UiLayers};
}
mod load_table;
mod loading;
mod menu;
mod menu_load;
mod options;
mod screen;
pub mod state;

pub use classes::equip_txn::{
    apply_pending_class_equip, sync_class_change_allowed, sync_class_equip_state,
};
pub use classes::equip_txn::{
    run_class_availability as update_class_availability, run_class_equip as update_class_equip,
};
pub use classes::icons::warm_class_select_icons as update_warm_class_select_icons;
pub use classes::icons::{ClassSelectIconCache, UiAssetRoot};
pub use classes::select::{
    ClassChangeAllowed, ClassChangeBlockReason, ClassSelectHighlight, ClassSelectOverlayOpen,
    ClassSelectPhase, ClassSelectStatus, OverlayScreenRuntime, PendingClassEquip,
    accept_class_equip, class_index_by_name, commit_class_equip, reject_class_equip,
};
pub use classes::setup::{ClassEditRow, ClassLoadoutCatalog, ClassPickerFolder, ClassSlotState};
pub use classes::store::SessionClassStore;
pub use community_servers::CommunityServers;
pub use frame::{AppScreen, LaunchIdentity, LaunchReport};
pub use frame::{ClassPreset, showcase_classes};
pub use gap_hud::GapHud;
pub use launch_report::publish_gap_hud;
pub use layers::{UiDraw, UiLayer, UiLayers};
pub use loading::{LoadProgress, LoadingPreviewSource, LoadingRuntime, LoadingScreen};
pub use menu::MenuMapList;
pub use menu::run_menu_stores as update_menu_stores;
pub use menu_load::MenuStringsRuntime;
pub use menu_load::run_menu_load as pre_update_menu_load;
pub use options::{BindingView, PresentModeOverride, WindowControlRuntime};

pub fn update_gap_hud(
    frame: &frame::FrameState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    publish_gap_hud(frame, ui);
    crate::gap_hud::update_gap_ui(frame, session, ui);
}
pub use screen::layers_for_screen;
pub use state::UiState;

pub use menu::install_frontend_menus;

pub mod native_ui;
