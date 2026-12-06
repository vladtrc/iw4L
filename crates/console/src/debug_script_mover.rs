use net::NetState;
use sim::ClientAction;

use crate::{ConsoleCommand, ConsoleLine, ConsoleRegistry, ConsoleSettings, ConsoleState};

pub(crate) fn register_debug_script_mover_commands(registry: &mut ConsoleRegistry) {
    if registry.resolve("rotatevelocity").is_none() {
        registry.register(crate::CommandSpec::new("rotatevelocity").usage(
            "rotatevelocity <deg_per_sec> — supplied GSC rotatevelocity speed on spawned fan blades (listen)",
        ));
    }
}

pub(crate) fn route_debug_script_mover_commands(
    commands: &[ConsoleCommand],
    console: &mut ConsoleState,
    settings: &ConsoleSettings,
    line: &mut ConsoleLine,
    net: &mut NetState,
) {
    let capacity = settings.log_capacity;
    let echo = |msg: String, console: &mut ConsoleState, line: &mut ConsoleLine| {
        diag::info!(Console, "{msg}");
        line.0 = msg.clone();
        console.echo(msg, capacity);
    };

    for cmd in commands {
        if cmd.name != "rotatevelocity" {
            continue;
        }
        if cmd.args.len() != 1 {
            echo("usage: rotatevelocity <deg_per_sec>".into(), console, line);
            continue;
        }
        let speed = match cmd.args[0].parse::<f32>() {
            Ok(v) if v.is_finite() => v,
            _ => {
                echo(
                    format!("rotatevelocity: not a finite number `{}`", cmd.args[0]),
                    console,
                    line,
                );
                continue;
            }
        };
        if net
            .authority_world
            .as_ref()
            .is_some_and(|a| !a.0.cheats_enabled())
        {
            echo("rotatevelocity: cheats are off".into(), console, line);
            continue;
        }
        if let Err(error) = net.action_inbox.push(
            net.local_present_client.0,
            ClientAction::BeginScriptMoverRotateVelocity { speed },
        ) {
            echo(format!("rotatevelocity: {error}"), console, line);
            continue;
        }
        echo(
            format!("rotatevelocity: queued speed={speed} (supplied, not randomfloatrange)"),
            console,
            line,
        );
    }
}
