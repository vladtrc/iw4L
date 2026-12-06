use crate::{BindButton, KeyBinds};

fn script_key_name(button: BindButton) -> String {
    let display = crate::binds::display_button(button);
    match display.as_str() {
        "QUOTE" => "'",
        "COMMA" => ",",
        "PERIOD" => ".",
        "SLASH" => "/",
        "MINUS" => "-",
        "EQUAL" => "=",
        "BRACKETLEFT" => "[",
        "BRACKETRIGHT" => "]",
        "BACKSLASH" => "\\",
        _ => return display,
    }
    .into()
}

pub(crate) fn snapshot(binds: &KeyBinds) -> sim::LocalKeyBindings {
    let mut keys: Vec<_> = binds
        .iter()
        .filter(|(button, _)| !matches!(button, BindButton::Pad(_)))
        .collect();
    // Modifier aliases need stable physical-key order, independent of HashMap iteration.
    keys.sort_by_key(|(button, _)| crate::binds::host_keynum(*button));
    sim::LocalKeyBindings::from_commands(keys.into_iter().filter_map(|(button, id)| {
        input_iw4::command_name(id).map(|command| (script_key_name(button), command.to_owned()))
    }))
}

pub(crate) fn sync(
    net: &mut net::NetState,
    session: &mut session::SessionState,
    console: &mut crate::ConsoleDomain,
) {
    let rev = console.key_binds.rev();
    if console.last_local_input_binds_rev == Some(rev) {
        return;
    }
    console.last_local_input_binds_rev = Some(rev);
    let current = snapshot(console.key_binds.get());
    if session.local_key_bindings.as_ref() != Some(&current) {
        session.local_key_bindings = Some(current.clone());
    }
    if let Some(authority) = net.authority_world.as_mut() {
        authority.0.set_local_key_bindings(current);
    }
}
