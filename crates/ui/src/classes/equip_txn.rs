use frame::FrameState;
use net::NetState;
use sim::{ClassId, ClientAction, ClientLifecycle};

use crate::UiState;
use crate::classes::select::{ClassSelectPhase, accept_class_equip, reject_class_equip};

fn resolve_personal_class(
    session: &session::SessionState,
    ui: &UiState,
    index: usize,
) -> Result<sim::PersonalClass, String> {
    let store = ui.class_store.get();
    if let Some(slot) = store.slots.get(index) {
        store
            .lock_reason(index)
            .map_or_else(
                || {
                    ui.class_catalog
                        .get()
                        .validate_progression(slot, session.local_player_data.get())
                },
                Err,
            )
            .and_then(|()| {
                let weapons = session
                    .prepared_weapons
                    .as_ref()
                    .ok_or_else(|| "Weapon catalog is not ready".to_owned())?;
                let row = session::ClassRow::from(&frame::HostClassSlot::from(slot));
                session::loadout::resolve_personal_class(&row, weapons.registry())
            })
    } else {
        Ok(sim::PersonalClass::default())
    }
}

pub fn apply_pending_class_equip(
    net: &mut NetState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    let Some(index) = ui.pending_class_equip.0.take() else {
        return;
    };
    if !net.signon.may_select_class() {
        let reason = net
            .signon
            .phase
            .status_line()
            .unwrap_or_else(|| "signon not Active".to_owned());
        diag::info!(Ui, "class equip: dropped class={} — {reason}", index);
        reject_class_equip(
            &mut ui.class_select_phase,
            &mut ui.class_select_status,
            reason,
        );
        return;
    }
    let loadout = match resolve_personal_class(session, ui, index) {
        Ok(loadout) => loadout,
        Err(reason) => {
            reject_class_equip(
                &mut ui.class_select_phase,
                &mut ui.class_select_status,
                reason,
            );
            return;
        }
    };

    if let Err(error) = net.action_inbox.push(
        net.local_present_client.0,
        ClientAction::SelectClass {
            class_id: ClassId(index as u32),
            loadout,
        },
    ) {
        diag::info!(Ui, "class equip: class={} not queued — {error}", index);
        reject_class_equip(
            &mut ui.class_select_phase,
            &mut ui.class_select_status,
            format!("not queued — {error}"),
        );
        return;
    }
    diag::info!(
        Ui,
        "class select: queued SelectClass class={} id={} (queued→gather→step→codec→present)",
        index,
        index
    );
}

pub fn sync_class_change_allowed(net: &NetState, ui: &mut UiState) {
    if !net.signon.may_select_class() {
        let reason = net
            .signon
            .phase
            .status_line()
            .unwrap_or_else(|| "class change not allowed (signon not Active)".to_owned());
        if ui.class_change_allowed.0 {
            ui.class_change_allowed.0 = false;
        }
        if ui.class_change_block_reason.0.as_deref() != Some(reason.as_str()) {
            ui.class_change_block_reason.0 = Some(reason);
        }
        return;
    }
    let (next_allowed, reason) = match net
        .presented
        .snapshot()
        .and_then(|s| s.meta.for_client(net.local_present_client.0))
    {
        Some(meta) => match meta.lifecycle {
            ClientLifecycle::Alive
            | ClientLifecycle::Dead
            | ClientLifecycle::ChoosingClass
            | ClientLifecycle::Spectating
            | ClientLifecycle::Connecting => (true, None),
            other => (
                false,
                Some(format!("class change not allowed (lifecycle={other:?})")),
            ),
        },
        None if ui.class_overlay_open.0 => (true, None),
        None => (
            false,
            Some("class change not allowed (no match loaded)".to_owned()),
        ),
    };
    if ui.class_change_allowed.0 != next_allowed {
        ui.class_change_allowed.0 = next_allowed;
    }
    if ui.class_change_block_reason.0.as_deref() != reason.as_deref() {
        ui.class_change_block_reason.0 = reason;
    }
}

pub fn sync_class_equip_state(net: &NetState, ui: &mut UiState) {
    let ClassSelectPhase::Pending { class_index } = ui.class_select_phase else {
        return;
    };
    if net.action_inbox.is_pending() {
        return;
    }
    let Some(meta) = net
        .presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(net.local_present_client.0))
    else {
        return;
    };
    let class_id = ClassId(class_index as u32);
    if let Some((refused, reason)) = meta.class_refusal.filter(|(id, _)| *id == class_id) {
        reject_class_equip(
            &mut ui.class_select_phase,
            &mut ui.class_select_status,
            reason.as_str(),
        );
        diag::info!(
            Ui,
            "class select: state refused id={} reason={}",
            refused.0,
            reason.as_str()
        );
    } else if meta.equipped_class == Some(class_id) {
        accept_class_equip(
            &mut ui.equipped_class,
            &mut ui.class_select_phase,
            &mut ui.class_overlay_open,
        );
        diag::info!(Ui, "class select: state equipped id={}", class_id.0);
    }
}

pub(crate) fn run_class_availability(
    frame: &mut FrameState,
    net: &NetState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    consume_class_select_handoff(frame, session, ui);
    sync_server_class_families(frame, net, ui);
    publish_class_availability(frame, session, ui);
}

pub(crate) fn run_class_equip(
    frame: &FrameState,
    net: &mut NetState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    if frame.in_match() {
        publish_signon_class_status(net, ui);
    }
    sync_class_change_allowed(net, ui);
    if frame.in_match() {
        apply_pending_class_equip(net, session, ui);
        sync_class_equip_state(net, ui);
    }
}

fn sync_server_class_families(frame: &FrameState, net: &NetState, ui: &mut UiState) {
    let selected = net
        .master_bridge
        .as_ref()
        .and_then(|bridge| bridge.state().families())
        .or_else(|| {
            frame
                .in_match()
                .then(|| frame.asset_families.clone())
                .flatten()
        });
    if ui.class_store.get().server_families() != selected {
        ui.class_store.get_mut().set_server_families(selected);
    }
}

fn publish_class_availability(
    frame: &mut FrameState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    let revs = (
        ui.class_store.rev(),
        ui.class_catalog.rev(),
        session.local_player_data.rev(),
    );
    if ui.last_avail_revs == Some(revs) && frame.ui_menu_dvars.get("ui_class_unavailable_0").is_some()
    {
        return;
    }
    ui.last_avail_revs = Some(revs);
    let store = ui.class_store.get();
    let catalog = ui.class_catalog.get();
    let player_data = session.local_player_data.get();
    let feature_lock = catalog.progression_lock("cac", player_data);
    frame.ui_menu_dvars.set(
        "ui_class_feature_lock",
        feature_lock.clone().unwrap_or(String::new()),
    );
    for index in 0..sim::match_state::PERSONAL_CLASS_SLOTS {
        let reason = feature_lock
            .clone()
            .or_else(|| {
                (!player_data.custom_class_available(index))
                    .then(|| "Custom class slot is locked".to_owned())
            })
            .or_else(|| {
                store.slots.get(index).map_or_else(
                    || Some("Class is unavailable".to_owned()),
                    |slot| {
                        store.lock_reason(index).or_else(|| {
                            catalog
                                .validate_class(slot)
                                .and_then(|()| catalog.validate_progression(slot, player_data))
                                .err()
                        })
                    },
                )
            });
        frame.ui_menu_dvars.set(
            &format!("ui_class_unavailable_{index}"),
            reason.unwrap_or(String::new()),
        );
    }
}

fn consume_class_select_handoff(
    frame: &mut FrameState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    if !frame.class_select_handoff.pending {
        return;
    }
    let Some(weapons) = session.prepared_weapons.as_ref() else {
        return;
    };
    let catalog = ui.class_catalog.get_mut();
    let revision = catalog.revision.wrapping_add(1);
    let mut updated = crate::ClassLoadoutCatalog::from_editor_catalog(std::sync::Arc::new(
        weapons.registry().editor_catalog(),
    ));
    if let Some(table) = session
        .frontend_content
        .as_ref()
        .and_then(|menus| menus.menus.string_table("mp/perkTable.csv"))
    {
        updated = updated.with_perk_table(table);
    }
    updated.perks = catalog.perks.clone();
    updated.deathstreak = catalog.deathstreak.clone();
    for (key, preview) in &catalog.previews {
        if asset_core::AssetKey::parse(key).is_err() {
            updated.previews.insert(key.clone(), preview.clone());
        } else if let Some(current) = updated.previews.get_mut(key) {
            if current.desc_key.is_empty() {
                current.desc_key.clone_from(&preview.desc_key);
            }
            current.bars.clone_from(&preview.bars);
        }
    }
    *catalog = updated;
    catalog.revision = revision;
    catalog.primary = std::mem::take(&mut frame.class_select_handoff.primary);
    catalog.secondary = std::mem::take(&mut frame.class_select_handoff.secondary);
    catalog.lethal = std::mem::take(&mut frame.class_select_handoff.lethal);
    catalog.tactical = std::mem::take(&mut frame.class_select_handoff.tactical);
    catalog.excluded = std::mem::take(&mut frame.class_select_handoff.excluded);
    ui.class_store
        .get_mut()
        .apply_coverage_locks(std::mem::take(&mut frame.class_select_handoff.lock_reasons));
    frame.class_select_handoff.pending = false;
}

fn publish_signon_class_status(net: &NetState, ui: &mut UiState) {
    if ui.class_select_phase.is_pending() {
        return;
    }
    match net.signon.phase.status_line() {
        Some(line) => {
            if ui.class_select_status.0.as_deref() != Some(line.as_str()) {
                ui.class_select_status.0 = Some(line);
            }
        }
        None => {
            if ui.class_select_status.0.as_deref().is_some_and(|line| {
                line.starts_with("waiting for host") || line.starts_with("handshake rejected")
            }) {
                ui.class_select_status.0 = None;
            }
        }
    }
}
