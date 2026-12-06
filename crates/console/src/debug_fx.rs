use render_fx::FxDumpRequest;

use crate::{ConsoleCommand, ConsoleLine, ConsoleRegistry, ConsoleSettings, ConsoleState};

pub(crate) fn register_debug_fx_commands(registry: &mut ConsoleRegistry) {
    if registry.resolve("fx_dump").is_none() {
        registry.register(
            crate::CommandSpec::new("fx_dump")
                .usage("fx_dump [radius] — log nearby CodeMesh sprites (needs a live world)"),
        );
    }
}

pub(crate) fn route_debug_fx_commands(
    commands: &[ConsoleCommand],
    console: &mut ConsoleState,
    settings: &ConsoleSettings,
    line: &mut ConsoleLine,
    dump: &mut FxDumpRequest,
) {
    let capacity = settings.log_capacity;
    let echo = |msg: String, console: &mut ConsoleState, line: &mut ConsoleLine| {
        diag::info!(Console, "{msg}");
        line.0 = msg.clone();
        console.echo(msg, capacity);
    };

    for cmd in commands {
        if cmd.name != "fx_dump" {
            continue;
        }
        match cmd.args.as_slice() {
            [] => {}
            [radius] => match radius.parse::<f32>() {
                Ok(value) if value.is_finite() && value > 0.0 => dump.radius = value,
                _ => {
                    echo(
                        format!("usage: fx_dump [radius] (got `{radius}`)"),
                        console,
                        line,
                    );
                    continue;
                }
            },
            _ => {
                echo("usage: fx_dump [radius]".into(), console, line);
                continue;
            }
        }
        dump.pending = true;
        echo(
            format!(
                "fx_dump: queued radius={:.0} (next Effects tick)",
                dump.radius
            ),
            console,
            line,
        );
    }
}
