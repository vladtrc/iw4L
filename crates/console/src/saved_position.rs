use sim::ClientAction;

use crate::{ConsoleCommand, ConsoleDomain, ConsoleRegistry};

#[derive(Default)]
pub(crate) struct SavedPosition {
    saved: Option<([f32; 3], [f32; 3])>,
    on_spawn: bool,
}

pub(crate) fn register_saved_position_commands(registry: &mut ConsoleRegistry) {
    for (name, usage) in [
        ("save", "save — remember the player's position and view"),
        (
            "load",
            "load — move the player to the saved position (needs cheats)",
        ),
        (
            "loadspawn",
            "loadspawn [on|off] — move the player to the saved position on every respawn (needs cheats)",
        ),
    ] {
        if registry.resolve(name).is_none() {
            registry.register(crate::CommandSpec::new(name).usage(usage));
        }
    }
}

fn load_position(
    net: &mut net::NetState,
    command: &str,
    saved: Option<([f32; 3], [f32; 3])>,
    console: &mut ConsoleDomain,
) {
    let client = net.local_present_client.0;
    let Some((origin, angles)) = saved else {
        console.echo_line(format!("{command}: nothing saved — use save first"));
        return;
    };
    if net
        .authority_world
        .as_ref()
        .is_some_and(|a| !a.0.cheats_enabled())
    {
        console.echo_line(format!("{command}: cheats are off"));
        return;
    }
    if let Err(error) =
        crate::client_actions::push_client_action(net, client, ClientAction::Move { origin, angles })
    {
        console.echo_line(format!("{command}: {error}"));
        return;
    }
    console.echo_line(format!(
        "{command}: moved to {:.1} {:.1} {:.1} yaw={:.0} pitch={:.0}",
        origin[0], origin[1], origin[2], angles[1], angles[0]
    ));
}

pub(crate) fn route_saved_position_commands(
    commands: &[ConsoleCommand],
    frame: &frame::FrameState,
    net: &mut net::NetState,
    console: &mut ConsoleDomain,
) {
    for cmd in commands {
        match cmd.name.as_str() {
            "save" => match net
                .local_presentation()
                .alive_player()
                .map(|ps| (ps.origin, ps.viewangles))
            {
                Some((origin, viewangles)) => {
                    console.saved_position.saved = Some((origin, viewangles));
                    console.echo_line(format!(
                        "save: {:.1} {:.1} {:.1} yaw={:.0} pitch={:.0}",
                        origin[0], origin[1], origin[2], viewangles[1], viewangles[0]
                    ));
                }
                None => console.echo_line("save: not Alive — spawn a class first"),
            },
            "load" => {
                if net.local_presentation().alive_player().is_none() {
                    console.echo_line("load: not Alive — spawn a class first");
                    continue;
                }
                let saved = console.saved_position.saved;
                load_position(net, "load", saved, console);
            }
            "loadspawn" => {
                let on = match cmd.args.first().map(String::as_str) {
                    None => !console.saved_position.on_spawn,
                    Some("on" | "1") => true,
                    Some("off" | "0") => false,
                    Some(other) => {
                        console.echo_line(format!("usage: loadspawn [on|off] (got `{other}`)"));
                        continue;
                    }
                };
                console.saved_position.on_spawn = on;
                console.echo_line(match (on, console.saved_position.saved.is_some()) {
                    (true, true) => "loadspawn on: respawns move to the saved position",
                    (true, false) => "loadspawn on: nothing saved yet — use save",
                    (false, _) => "loadspawn off",
                });
            }
            _ => {}
        }
    }

    let client = net.local_present_client.0;
    let respawned = frame
        .life_started
        .read(&mut console.saved_position_life_cursor)
        .any(|life| life.client == client.0);
    if respawned && console.saved_position.on_spawn && console.saved_position.saved.is_some() {
        let saved = console.saved_position.saved;
        load_position(net, "loadspawn", saved, console);
    }
}
