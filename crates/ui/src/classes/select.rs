use frame::{AppScreen, FrameState, RuntimeRole};
use net::NetState;

use crate::UiState;
use crate::classes::store::SessionClassStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClassSelectOverlayOpen(pub bool);

pub(crate) fn overlay_open_after_screen(
    prev: Option<AppScreen>,
    now: AppScreen,
    replay: bool,
    failed: bool,
    currently_open: bool,
) -> bool {
    if failed || replay {
        return false;
    }
    if matches!(now, AppScreen::ClassSelect) {
        if !matches!(prev, Some(AppScreen::ClassSelect)) {
            return true;
        }
        return currently_open;
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClassChangeAllowed(pub bool);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ClassChangeBlockReason(pub Option<String>);

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ClassSelectPhase {
    #[default]
    Interactive,
    Pending {
        class_index: usize,
    },
}

impl ClassSelectPhase {
    pub fn is_pending(&self) -> bool {
        matches!(self, Self::Pending { .. })
    }
}

#[derive(Debug, Default)]
pub struct PendingClassEquip(pub Option<usize>);

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ClassSelectStatus(pub Option<String>);

#[derive(Debug, Clone, Copy, Default)]
pub struct ClassSelectHighlight(pub usize);

pub fn class_index_by_name(store: &SessionClassStore, name: &str) -> Option<usize> {
    if let Ok(index) = name.parse::<usize>()
        && index < store.slots.len()
    {
        return Some(index);
    }
    store
        .slots
        .iter()
        .position(|slot| slot.name.eq_ignore_ascii_case(name))
}

pub fn commit_class_equip(
    index: usize,
    store: &mut SessionClassStore,
    highlight: &mut ClassSelectHighlight,
    phase: &mut ClassSelectPhase,
    pending: &mut PendingClassEquip,
    status: &mut ClassSelectStatus,
) -> Result<(), String> {
    if phase.is_pending() {
        return Err("equip already pending".into());
    }
    u32::try_from(index).map_err(|_| "class index exceeds wire capacity".to_owned())?;
    if let Some(reason) = store.lock_reason(index) {
        status.0 = Some(reason.clone());
        return Err(reason);
    }
    if store.slots.get(index).is_some() {
        highlight.0 = index;
        store.selected = index;
    }
    pending.0 = Some(index);
    *phase = ClassSelectPhase::Pending { class_index: index };
    status.0 = None;
    Ok(())
}

pub fn accept_class_equip(
    equipped: &mut crate::classes::store::EquippedClass,
    phase: &mut ClassSelectPhase,
    overlay: &mut ClassSelectOverlayOpen,
) {
    if let ClassSelectPhase::Pending { class_index } = *phase {
        equipped.0 = Some(class_index);
        *phase = ClassSelectPhase::Interactive;
        overlay.0 = false;
    }
}

pub fn reject_class_equip(
    phase: &mut ClassSelectPhase,
    status: &mut ClassSelectStatus,
    reason: impl Into<String>,
) {
    *phase = ClassSelectPhase::Interactive;
    status.0 = Some(reason.into());
}

#[derive(Default)]
pub struct OverlayScreenRuntime {
    last: Option<AppScreen>,
}

impl OverlayScreenRuntime {
    pub fn update(&mut self, frame: &FrameState, net: &NetState, ui: &mut UiState) {
        let screen = frame.screen;
        let replay = frame.role == RuntimeRole::Replay;
        let failed = net.signon.phase.is_failed();
        let next =
            overlay_open_after_screen(self.last, screen, replay, failed, ui.class_overlay_open.0);
        if ui.class_overlay_open.0 != next {
            ui.class_overlay_open.0 = next;
        }
        self.last = Some(screen);
    }
}
