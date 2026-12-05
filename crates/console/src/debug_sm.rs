use render_frontend::prepare::scene::view_parms::{SmEnableDvar, SmSunEnableDvar};

use crate::{ConsoleCommand, ConsoleLine, ConsoleRegistry, ConsoleSettings, ConsoleState};

pub(crate) fn register_sm_commands(registry: &mut ConsoleRegistry) {
    if registry.resolve("sm_enable").is_none() {
        registry.register(
            crate::CommandSpec::new("sm_enable").usage("sm_enable [0|1] — shadow-map gate"),
        );
    }
    if registry.resolve("sm_sunEnable").is_none() {
        registry.register(
            crate::CommandSpec::new("sm_sunEnable").usage("sm_sunEnable [0|1] — used bits 1..=sun"),
        );
    }
}

pub(crate) fn route_sm_commands(
    commands: &[ConsoleCommand],
    console: &mut ConsoleState,
    settings: &ConsoleSettings,
    line: &mut ConsoleLine,
    sm_enable: &mut SmEnableDvar,
    sm_sun: &mut SmSunEnableDvar,
) {
    let capacity = settings.log_capacity;
    let echo = |msg: String, console: &mut ConsoleState, line: &mut ConsoleLine| {
        diag::info!(Console, "{msg}");
        line.0 = msg.clone();
        console.echo(msg, capacity);
    };

    for cmd in commands {
        match cmd.name.as_str() {
            "sm_enable" => match cmd.args.as_slice() {
                [] => echo(
                    format!("sm_enable = {}", format_opt(sm_enable.enabled)),
                    console,
                    line,
                ),
                [arg] => match parse_enable(arg) {
                    Some(v) => {
                        sm_enable.enabled = Some(v);
                        echo(format!("sm_enable = {}", u8::from(v)), console, line);
                    }
                    None => echo("usage: sm_enable [0|1]".into(), console, line),
                },
                _ => echo("usage: sm_enable [0|1]".into(), console, line),
            },
            "sm_sunEnable" => match cmd.args.as_slice() {
                [] => echo(
                    format!("sm_sunEnable = {}", format_opt(sm_sun.enabled)),
                    console,
                    line,
                ),
                [arg] => match parse_enable(arg) {
                    Some(v) => {
                        sm_sun.enabled = Some(v);
                        echo(format!("sm_sunEnable = {}", u8::from(v)), console, line);
                    }
                    None => echo("usage: sm_sunEnable [0|1]".into(), console, line),
                },
                _ => echo("usage: sm_sunEnable [0|1]".into(), console, line),
            },
            _ => {}
        }
    }
}

fn format_opt(v: Option<bool>) -> &'static str {
    match v {
        None => "unread",
        Some(true) => "1",
        Some(false) => "0",
    }
}

fn parse_enable(arg: &str) -> Option<bool> {
    match arg {
        "1" | "on" | "true" => Some(true),
        "0" | "off" | "false" => Some(false),
        _ => None,
    }
}
