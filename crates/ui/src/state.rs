//! Plain-Rust UI domain state owned by the composition root.
use crate::barracks::BarracksProfile;
use crate::classes::icons::{ClassSelectIconCache, DecodedClassIcons, UiAssetRoot};
use crate::classes::select::{
    ClassChangeAllowed, ClassChangeBlockReason, ClassSelectHighlight, ClassSelectOverlayOpen,
    ClassSelectPhase, ClassSelectStatus, PendingClassEquip,
};
use crate::classes::setup::ClassLoadoutCatalog;
use crate::classes::store::{ClassStoreFile, EquippedClass, SessionClassStore};
use crate::community_servers::CommunityServers;
use crate::frontend::maps::MapPresentation;
use crate::gap_hud::GapHud;
use crate::menu::MenuMapList;
use crate::native_ui::{NativeUi, NativeUiFont};
use crate::options::{BindingView, PresentModeOverride};
use assets::LoadingPreviewSource;
use async_task::Task;
use frame::{FrameState, JournalCursor, Tracked, TransitionCursor};

pub struct UiState {
    // Native UI canvas & font
    pub native_ui: NativeUi,
    pub font: NativeUiFont,

    // App-scoped UI state
    pub menu_maps: MenuMapList,
    pub map_presentation: MapPresentation,
    pub community_servers: CommunityServers,
    pub barracks_profile: BarracksProfile,
    pub class_catalog: Tracked<ClassLoadoutCatalog>,
    pub binding_view: BindingView,
    pub present_mode_override: Option<PresentModeOverride>,
    pub class_store: Tracked<SessionClassStore>,
    pub(crate) class_store_file: ClassStoreFile,
    pub class_overlay_open: ClassSelectOverlayOpen,
    pub class_change_allowed: ClassChangeAllowed,
    pub class_change_block_reason: ClassChangeBlockReason,
    pub class_highlight: ClassSelectHighlight,
    pub class_icon_cache: ClassSelectIconCache,
    pub ui_asset_root: UiAssetRoot,
    pub gap_hud: Tracked<GapHud>,
    pub loading_preview_source: Option<LoadingPreviewSource>,

    // Match-scoped UI state (cleared on exit_match_scope)
    pub equipped_class: EquippedClass,
    pub pending_class_equip: PendingClassEquip,
    pub class_select_phase: ClassSelectPhase,
    pub class_select_status: ClassSelectStatus,

    // Internal per-system state & change-detection tracking
    pub(crate) map_load_approved_cursor: JournalCursor,
    pub(crate) scope_return_cursor: TransitionCursor,
    pub(crate) icon_warm_pending: Option<(u64, Task<DecodedClassIcons>)>,
    pub(crate) last_host_class_store_rev: u64,
    pub(crate) last_saved_class_store_rev: u64,
    pub(crate) last_avail_revs: Option<(u64, u64, u64)>,
    pub(crate) last_gap_hud_rev: u64,
    pub(crate) last_gap_publish_revs: Option<(u64, u64, u64)>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            native_ui: NativeUi::default(),
            font: NativeUiFont::default(),
            menu_maps: MenuMapList::default(),
            map_presentation: MapPresentation::default(),
            community_servers: CommunityServers::default(),
            barracks_profile: BarracksProfile::default(),
            class_catalog: Tracked::default(),
            binding_view: BindingView::default(),
            present_mode_override: None,
            class_store: Tracked::default(),
            class_store_file: ClassStoreFile::default(),
            class_overlay_open: ClassSelectOverlayOpen::default(),
            class_change_allowed: ClassChangeAllowed::default(),
            class_change_block_reason: ClassChangeBlockReason::default(),
            class_highlight: ClassSelectHighlight::default(),
            class_icon_cache: ClassSelectIconCache::default(),
            ui_asset_root: UiAssetRoot::default(),
            gap_hud: Tracked::default(),
            loading_preview_source: None,
            equipped_class: EquippedClass::default(),
            pending_class_equip: PendingClassEquip::default(),
            class_select_phase: ClassSelectPhase::default(),
            class_select_status: ClassSelectStatus::default(),
            map_load_approved_cursor: JournalCursor::default(),
            scope_return_cursor: TransitionCursor::default(),
            icon_warm_pending: None,
            last_host_class_store_rev: u64::MAX,
            last_saved_class_store_rev: u64::MAX,
            last_avail_revs: None,
            last_gap_hud_rev: u64::MAX,
            last_gap_publish_revs: None,
        }
    }
}

impl UiState {
    pub fn exit_match_scope(&mut self, frame: &mut FrameState) {
        frame.class_select_handoff = frame::ClassSelectHandoff::default();
        self.equipped_class = EquippedClass::default();
        self.pending_class_equip = PendingClassEquip::default();
        self.class_select_phase = ClassSelectPhase::default();
        self.class_select_status = ClassSelectStatus::default();
    }
}
