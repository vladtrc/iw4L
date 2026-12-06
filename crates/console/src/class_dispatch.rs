use crate::plugin::{Hold, WaitKind};
use net::{SignonPhase, SignonState};
use ui::{
    SessionClassStore, UiState, class_index_by_name, commit_class_equip,
};

use crate::{ConsoleCommand, ConsoleDomain};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SpawnGate {
    EquipNow,
    WaitForAdmission,
    RefuseNow,
}

pub(crate) fn spawn_gate(change_allowed: bool, background: bool) -> SpawnGate {
    match (change_allowed, background) {
        (true, _) => SpawnGate::EquipNow,
        (false, true) => SpawnGate::RefuseNow,
        (false, false) => SpawnGate::WaitForAdmission,
    }
}

fn commit_spawn(
    ui: &mut UiState,
    class: Option<&str>,
    background: bool,
    console: &mut ConsoleDomain,
) {
    let index = match class {
        None => ui.class_highlight.0,
        Some(arg) => match class_index_by_name(ui.class_store.get(), arg)
            .or_else(|| arg.parse().ok())
        {
            Some(index) => index,
            None => {
                console.echo_line(format!("spawn: unknown_class `{arg}`"));
                return;
            }
        },
    };
    match commit_class_equip(
        index,
        ui.class_store.get_mut(),
        &mut ui.class_highlight,
        &mut ui.class_select_phase,
        &mut ui.pending_class_equip,
        &mut ui.class_select_status,
    ) {
        Ok(()) => {
            if !background {
                console.dispatch.wait(WaitKind::Spawn);
                console.echo_line(format!(
                    "spawn: equip {} -> Pending (sync until InGame)",
                    describe_slot(ui.class_store.get(), index)
                ));
            } else {
                console.echo_line(format!(
                    "spawn &: equip {} -> Pending (async)",
                    describe_slot(ui.class_store.get(), index)
                ));
            }
        }
        Err(refusal) => console.echo_line(format!("spawn: {refusal}")),
    }
}

pub(crate) fn route_class_commands(
    commands: &[ConsoleCommand],
    ui: &mut UiState,
    console: &mut ConsoleDomain,
) {
    for cmd in commands {
        match cmd.name.as_str() {
            "class" => {
                let Some(arg) = cmd.args.first() else {
                    for msg in class_listing(ui.class_store.get(), ui.class_highlight.0) {
                        console.echo_line(msg);
                    }
                    continue;
                };
                let Some(index) = class_index_by_name(ui.class_store.get(), arg) else {
                    console.echo_line(format!(
                        "class: unknown_class `{arg}` — `class` lists the presets"
                    ));
                    continue;
                };
                if ui.class_select_phase.is_pending() {
                    console.echo_line("class: an Equip is already pending — wait for authority");
                    continue;
                }
                ui.class_highlight.0 = index;
                ui.class_store.get_mut().selected = index;
                console.echo_line(format!(
                    "class: selected {}",
                    describe_slot(ui.class_store.get(), index)
                ));
            }
            "spawn" => {
                match spawn_gate(
                    ui.class_change_allowed.0 && !ui.class_store.get().slots.is_empty(),
                    cmd.background,
                ) {
                    SpawnGate::RefuseNow => {
                        let reason = ui
                            .class_change_block_reason
                            .0
                            .clone()
                            .unwrap_or_else(|| "class change not allowed".to_owned());
                        console.echo_line(format!("spawn: {reason}"));
                    }
                    SpawnGate::WaitForAdmission => {
                        console
                            .dispatch
                            .wait(WaitKind::SpawnAdmission(cmd.args.first().cloned()));
                        console.echo_line("spawn: waiting for class select");
                    }
                    SpawnGate::EquipNow => commit_spawn(
                        ui,
                        cmd.args.first().map(String::as_str),
                        cmd.background,
                        console,
                    ),
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn complete_pending_spawn(
    ui: &mut UiState,
    signon: &SignonState,
    console: &mut ConsoleDomain,
) {
    if !matches!(
        console.dispatch.hold.as_ref().map(|hold| &hold.until),
        Some(WaitKind::SpawnAdmission(_))
    ) {
        return;
    }
    if signon.phase.is_failed() || matches!(signon.phase, SignonPhase::Cancelled) {
        let reason = signon
            .phase
            .status_line()
            .unwrap_or_else(|| "session failed".to_owned());
        console.dispatch.release();
        console.echo_line(format!("spawn: aborted — {reason}"));
        return;
    }
    if !ui.class_change_allowed.0 || ui.class_store.get().slots.is_empty() {
        return;
    }
    let Some(Hold {
        until: WaitKind::SpawnAdmission(class),
        ..
    }) = console.dispatch.hold.take()
    else {
        return;
    };
    commit_spawn(ui, class.as_deref(), false, console);
}

fn describe_slot(store: &SessionClassStore, index: usize) -> String {
    let Some(slot) = store.slots.get(index) else {
        return format!("{index} (missing)");
    };
    let lock = match store.lock_reason(index) {
        Some(reason) => format!(" LOCKED — {reason}"),
        None => String::new(),
    };
    format!(
        "{index} `{}` primary={} secondary={}{lock}",
        slot.name, slot.primary, slot.secondary
    )
}

fn class_listing(store: &SessionClassStore, highlight: usize) -> Vec<String> {
    let mut lines = Vec::with_capacity(store.slots.len() + 1);
    lines.push(format!(
        "class: {} presets, selected {highlight}",
        store.slots.len()
    ));
    for index in 0..store.slots.len() {
        let marker = if index == highlight { '>' } else { ' ' };
        lines.push(format!("{marker} {}", describe_slot(store, index)));
    }
    lines
}

pub fn class_completions(store: &SessionClassStore) -> Vec<String> {
    store.slots.iter().map(|slot| slot.name.clone()).collect()
}
