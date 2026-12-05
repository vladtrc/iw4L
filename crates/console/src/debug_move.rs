use crate::client_actions::push_client_action;
use crate::plugin::WaitKind;
use frame::FrameState;
use frame::clock::prelude::*;
use net::{NetState, PresentedSnapshot};
use sim::{ClientAction, ClientLifecycle, MatchPhase, SpawnPick};
use ui::UiState;
use ui::native_ui::canvas::{Canvas, text_width};

use crate::{ConsoleCommand, ConsoleDispatch, ConsoleDomain, ConsoleRegistry, plugin::WaitMovePose};

pub(crate) fn register_debug_move_commands(registry: &mut ConsoleRegistry) {
    if registry.resolve("showpos").is_none() {
        registry.register(
            crate::CommandSpec::new("showpos")
                .alias("debug_pos")
                .usage("showpos [on|off] — origin overlay (bare also prints once)"),
        );
    }
    if registry.resolve("move").is_none() {
        registry.register(
            crate::CommandSpec::new("move")
                .alias("tp")
                .usage("move <x> <y> <z> [yaw] [pitch] — write player origin (needs cheats)"),
        );
    }
    registry.register(crate::CommandSpec::new("noclip").usage(
        "noclip — toggle flight through walls; jump up, crouch down, sprint faster (needs cheats)",
    ));
    if registry.resolve("god").is_none() {
        registry.register(
            crate::CommandSpec::new("god").usage("god — toggle invincibility (needs cheats)"),
        );
    }
    if registry.resolve("projectile_flight").is_none() {
        registry.register(crate::CommandSpec::new("projectile_flight").usage(
            "projectile_flight — toggle bouncing projectiles and travel through portals (requires cheats)",
        ));
    }
    if registry.resolve("kill").is_none() {
        registry
            .register(crate::CommandSpec::new("kill").usage(
                "kill — ForceDeath the local player (needs cheats; invented, not COMMANDS)",
            ));
    }
    if registry.resolve("force_spawn").is_none() {
        registry.register(crate::CommandSpec::new("force_spawn").usage(
            "force_spawn [random <seed> | at <x> <y> <z> [yaw]] — respawn from any state through spawn resolution (needs cheats)",
        ));
    }
    if registry.resolve("damage").is_none() {
        registry.register(
            crate::CommandSpec::new("damage").usage(
                "damage [amount] — subtract Alive health (default 40; needs cheats; invented)",
            ),
        );
    }
    if registry.resolve("look").is_none() {
        registry.register(
            crate::CommandSpec::new("look")
                .usage("look <yaw> <pitch> — write LookState + authority angles (needs cheats)"),
        );
    }
    if registry.resolve("name").is_none() {
        registry.register(
            crate::CommandSpec::new("name")
                .usage("name [string] — write clientState.name[16] for the local client"),
        );
    }
    if registry.resolve("nudge").is_none() {
        registry.register(crate::CommandSpec::new("nudge").usage(
            "nudge <dx> <dy> <dz> — authority-only origin shift, no teleport bit (needs cheats)",
        ));
    }
    if registry.resolve("end_grace_period").is_none() {
        registry.register(crate::CommandSpec::new("end_grace_period").usage(
            "end_grace_period — the stock grace period ends within a second (needs cheats; invented)",
        ));
    }
    if registry.resolve("force_match_start").is_none() {
        registry.register(crate::CommandSpec::new("force_match_start").usage(
            "force_match_start — skip waitForPlayers and matchStartTimer (needs cheats; invented)",
        ));
    }
}

pub(crate) fn route_debug_move_commands(
    commands: &[ConsoleCommand],
    net: &mut NetState,
    console: &mut ConsoleDomain,
) {
    let client_id = net.local_present_client.0;
    for cmd in commands {
        match cmd.name.as_str() {
            "showpos" | "debug_pos" => match cmd.args.first().map(String::as_str) {
                None => {
                    console.debug_pos_overlay.0 = true;
                    console.echo_line(format_showpos(&net.presented, client_id));
                }
                Some("on") | Some("1") => {
                    console.debug_pos_overlay.0 = true;
                    console.echo_line("showpos on");
                }
                Some("off") | Some("0") => {
                    console.debug_pos_overlay.0 = false;
                    console.echo_line("showpos off");
                }
                Some(other) => console.echo_line(format!("usage: showpos [on|off] (got `{other}`)")),
            },
            "move" | "tp" => match parse_move(&cmd.args, &net.presented, client_id) {
                Err(msg) => console.echo_line(msg),
                Ok((origin, angles)) => {
                    if !alive(&net.presented, client_id) {
                        console.echo_line("move: not Alive — spawn a class first");
                        continue;
                    }
                    if net
                        .authority_world
                        .as_ref()
                        .is_some_and(|a| !a.0.cheats_enabled())
                    {
                        console.echo_line("move: cheats are off");
                        continue;
                    }
                    if let Err(error) =
                        push_client_action(net, client_id, ClientAction::Move { origin, angles })
                    {
                        console.echo_line(format!("move: {error}"));
                        continue;
                    }
                    arm_wait_move(
                        &mut console.dispatch,
                        cmd.background,
                        client_id,
                        origin,
                        angles,
                        "move",
                    );
                    console.echo_line(format!(
                        "move: queued ({:.1} {:.1} {:.1}) yaw={:.0} pitch={:.0}{}",
                        origin[0],
                        origin[1],
                        origin[2],
                        angles[1],
                        angles[0],
                        if cmd.background {
                            " (async)"
                        } else {
                            " (sync until presented pose)"
                        }
                    ));
                }
            },
            "look" => match parse_look(&cmd.args, &net.presented, client_id) {
                Err(msg) => console.echo_line(msg),
                Ok((origin, angles)) => {
                    if !alive(&net.presented, client_id) {
                        console.echo_line("look: not Alive — spawn a class first");
                        continue;
                    }
                    if net
                        .authority_world
                        .as_ref()
                        .is_some_and(|a| !a.0.cheats_enabled())
                    {
                        console.echo_line("look: cheats are off");
                        continue;
                    }
                    if let Err(error) =
                        push_client_action(net, client_id, ClientAction::Move { origin, angles })
                    {
                        console.echo_line(format!("look: {error}"));
                        continue;
                    }
                    arm_wait_move(
                        &mut console.dispatch,
                        cmd.background,
                        client_id,
                        origin,
                        angles,
                        "look",
                    );
                    console.echo_line(format!(
                        "look: queued yaw={:.0} pitch={:.0}{}",
                        angles[1],
                        angles[0],
                        if cmd.background {
                            " (async)"
                        } else {
                            " (sync until presented pose)"
                        }
                    ));
                }
            },
            "god" | "noclip" => {
                if !cmd.args.is_empty() {
                    console.echo_line(format!("usage: {}", cmd.name));
                    continue;
                }
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line(format!("{}: cheats are off", cmd.name));
                    continue;
                }
                if !alive(&net.presented, client_id) {
                    console.echo_line(format!("{}: not Alive — spawn a class first", cmd.name));
                    continue;
                }
                if let Err(error) = push_client_action(
                    net,
                    client_id,
                    if cmd.name == "noclip" {
                        ClientAction::ToggleNoclip
                    } else {
                        ClientAction::ToggleGod
                    },
                ) {
                    console.echo_line(format!("{}: {error}", cmd.name));
                    continue;
                }
                console.echo_line(format!("{}: queued toggle", cmd.name));
            }
            "end_grace_period" => {
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("end_grace_period: cheats are off");
                    continue;
                }
                if let Err(error) = push_client_action(net, client_id, ClientAction::EndGracePeriod)
                {
                    console.echo_line(format!("end_grace_period: {error}"));
                    continue;
                }
                console.echo_line("end_grace_period: queued");
            }
            "projectile_flight" => {
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("projectile_flight: cheats are off");
                    continue;
                }
                if let Err(error) =
                    push_client_action(net, client_id, ClientAction::ToggleProjectileFlight)
                {
                    console.echo_line(format!("projectile_flight: {error}"));
                    continue;
                }
                console.echo_line("projectile_flight: queued toggle");
            }
            "kill" => {
                if !alive(&net.presented, client_id) {
                    console.echo_line("kill: not Alive — spawn a class first");
                    continue;
                }
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("kill: cheats are off");
                    continue;
                }
                if let Err(error) = push_client_action(net, client_id, ClientAction::ForceDeath) {
                    console.echo_line(format!("kill: {error}"));
                    continue;
                }
                console.echo_line("kill: queued ForceDeath");
            }
            "force_spawn" => {
                let pick = match parse_force_spawn(&cmd.args) {
                    Ok(pick) => pick,
                    Err(error) => {
                        console.echo_line(format!("force_spawn: {error}"));
                        continue;
                    }
                };
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("force_spawn: cheats are off");
                    continue;
                }
                if let Err(error) =
                    push_client_action(net, client_id, ClientAction::ForceSpawn { pick })
                {
                    console.echo_line(format!("force_spawn: {error}"));
                    continue;
                }
                if !cmd.background {
                    let life = net
                        .authority_world
                        .as_ref()
                        .and_then(|a| a.0.client_meta(client_id))
                        .map(|m| m.life_sequence)
                        .unwrap_or(sim::LifeSequence(0));
                    console.dispatch.wait(WaitKind::Alive(client_id, life));
                }
                console.echo_line(format!("force_spawn: queued {pick:?}"));
            }
            "damage" => {
                let amount = match cmd.args.first() {
                    None => Ok(40),
                    Some(raw) => raw
                        .parse::<i32>()
                        .map_err(|_| format!("usage: damage [amount] (got `{raw}`)")),
                };
                let amount = match amount {
                    Ok(n) if n > 0 => n,
                    Ok(_) => {
                        console.echo_line("damage: amount must be > 0");
                        continue;
                    }
                    Err(msg) => {
                        console.echo_line(msg);
                        continue;
                    }
                };
                if !alive(&net.presented, client_id) {
                    console.echo_line("damage: not Alive — spawn a class first");
                    continue;
                }
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("damage: cheats are off");
                    continue;
                }
                if let Err(error) =
                    push_client_action(net, client_id, ClientAction::DebugDamage { amount })
                {
                    console.echo_line(format!("damage: {error}"));
                    continue;
                }
                console.echo_line(format!("damage: queued {amount}"));
            }
            "nudge" => {
                if cmd.args.len() != 3 {
                    console.echo_line("usage: nudge <dx> <dy> <dz>");
                    continue;
                }
                if !alive(&net.presented, client_id) {
                    console.echo_line("nudge: not Alive — spawn a class first");
                    continue;
                }
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("nudge: cheats are off");
                    continue;
                }
                let parse = |s: &str| {
                    s.parse::<f32>()
                        .ok()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| format!("nudge: not a finite number `{s}`"))
                };
                let delta = match (
                    parse(&cmd.args[0]),
                    parse(&cmd.args[1]),
                    parse(&cmd.args[2]),
                ) {
                    (Ok(x), Ok(y), Ok(z)) => [x, y, z],
                    (Err(msg), _, _) | (_, Err(msg), _) | (_, _, Err(msg)) => {
                        console.echo_line(msg);
                        continue;
                    }
                };
                let Some(authority) = net.authority_world.as_mut() else {
                    console.echo_line("nudge: no authority world (not a listen host)");
                    continue;
                };
                authority.0.gate_nudge_origin(client_id, delta);
                console.echo_line(format!(
                    "nudge: authority origin += ({:.1} {:.1} {:.1})",
                    delta[0], delta[1], delta[2]
                ));
            }
            "name" => match cmd.args.as_slice() {
                [] => {
                    let shown = net
                        .presented
                        .snapshot()
                        .and_then(|s| s.meta.for_client(client_id))
                        .and_then(|m| entity_iw4::client_state_name(&m.name).map(str::to_owned));
                    match shown {
                        Some(n) => console.echo_line(format!("name is \"{n}\"")),
                        None => console.echo_line("name is \"\""),
                    }
                }
                [raw] => {
                    let packed = entity_iw4::pack_client_state_name(raw);
                    if let Err(error) =
                        push_client_action(net, client_id, ClientAction::SetName { name: packed })
                    {
                        console.echo_line(format!("name: {error}"));
                        continue;
                    }
                    console.echo_line(format!("name: queued `{raw}`"));
                }
                _ => console.echo_line("usage: name [string]"),
            },
            "force_match_start" => {
                if net
                    .authority_world
                    .as_ref()
                    .is_some_and(|a| !a.0.cheats_enabled())
                {
                    console.echo_line("force_match_start: cheats are off");
                    continue;
                }
                let Some(world) = net.authority_world.as_ref() else {
                    console.echo_line("force_match_start: no authority world (not a listen host)");
                    continue;
                };
                match world.0.phase() {
                    MatchPhase::Playing => {
                        console.echo_line("force_match_start: already playing");
                        continue;
                    }
                    MatchPhase::Warmup => {}
                    other => {
                        console.echo_line(format!(
                            "force_match_start: match is not in warmup (phase={other:?})"
                        ));
                        continue;
                    }
                }
                if let Err(error) = push_client_action(
                    net,
                    client_id,
                    ClientAction::SetMatchPhase {
                        phase: MatchPhase::Playing,
                    },
                ) {
                    console.echo_line(format!("force_match_start: {error}"));
                    continue;
                }
                if !cmd.background {
                    console.dispatch.wait(WaitKind::Playing);
                    console.echo_line(
                        "force_match_start: queued SetMatchPhase Playing (sync until Playing)",
                    );
                } else {
                    console
                        .echo_line("force_match_start &: queued SetMatchPhase Playing (async)");
                }
            }
            _ => {}
        }
    }
}

pub(crate) fn update_showpos_overlay(
    frame: &FrameState,
    net: &NetState,
    ui: &mut UiState,
    console: &mut ConsoleDomain,
) {
    if !console.debug_pos_overlay.0 {
        ui.native_ui
            .set(ui::native_ui::UiCanvasSlot::Diagnostics, None);
        return;
    }
    let text = format_showpos_live(
        &net.presented,
        net.local_present_client.0,
        net.authority_clock.tick,
        &frame.time,
        &net.action_input,
    );
    console.line.0 = text.clone();
    let Some(window) = frame.window.as_ref().map(|runtime| &runtime.window) else {
        ui.native_ui
            .set(ui::native_ui::UiCanvasSlot::Diagnostics, None);
        return;
    };
    let mut canvas = Canvas::new(window.width(), window.height());
    let width = text_width(&ui.font.0, 14., &text) + 12.;
    canvas.rect([12., 12., width, 26.], [0.02, 0.03, 0.04, 0.72]);
    canvas.text([18., 18.], 14., [0.95, 0.85, 0.40, 1.], text);
    ui.native_ui.set(
        ui::native_ui::UiCanvasSlot::Diagnostics,
        Some(std::sync::Arc::new(canvas)),
    );
}

pub(crate) fn clear_showpos_overlay(ui: &mut UiState) {
    ui.native_ui
        .set(ui::native_ui::UiCanvasSlot::Diagnostics, None);
}

fn alive(presented: &PresentedSnapshot, id: sim::ClientId) -> bool {
    presented
        .snapshot()
        .and_then(|s| s.meta.for_client(id))
        .is_some_and(|m| m.lifecycle == ClientLifecycle::Alive)
}

fn format_showpos(presented: &PresentedSnapshot, id: sim::ClientId) -> String {
    match presented.alive_player(id) {
        Some(ps) => {
            let eye_z = ps.origin[2] + ps.view_height_current;
            format!(
                "showpos origin={:.1} {:.1} {:.1}  eye={:.1} {:.1} {:.1}  yaw={:.0} pitch={:.0}",
                ps.origin[0],
                ps.origin[1],
                ps.origin[2],
                ps.origin[0],
                ps.origin[1],
                eye_z,
                ps.viewangles[1],
                ps.viewangles[0]
            )
        }
        None => "showpos: not Alive".into(),
    }
}

fn format_showpos_live(
    presented: &PresentedSnapshot,
    id: sim::ClientId,
    tick: u32,
    time: &Time,
    actions: &net::ClientActionInput,
) -> String {
    let life = presented
        .snapshot()
        .and_then(|s| s.meta.for_client(id))
        .map(|m| format!("{:?}", m.lifecycle))
        .unwrap_or_else(|| "—".into());
    let (origin, eye, yaw, pitch, vz, ground) = match presented.alive_player(id) {
        Some(ps) => {
            let eye_z = ps.origin[2] + ps.view_height_current;
            (
                format!(
                    "{:.0} {:.0} {:.0}",
                    ps.origin[0], ps.origin[1], ps.origin[2]
                ),
                format!("{:.0} {:.0} {:.0}", ps.origin[0], ps.origin[1], eye_z),
                ps.viewangles[1],
                ps.viewangles[0],
                ps.velocity[2],
                ps.ground_entity_num,
            )
        }
        None => ("—".into(), "—".into(), 0.0, 0.0, 0.0, -1),
    };
    let fps = if time.delta_secs() > 0.0 {
        1.0 / time.delta_secs()
    } else {
        0.0
    };
    let mut held_names = Vec::new();
    actions.client.kb.visit_active_names(|n| held_names.push(n));
    let held = if held_names.is_empty() {
        "—".into()
    } else {
        held_names.join(",")
    };
    format!(
        "showpos tick={tick} life={life} origin={origin} eye={eye} yaw={yaw:.0} pitch={pitch:.0} vz={vz:.0} ground={ground} held=[{held}] fps={fps:.0}"
    )
}

fn parse_move(
    args: &[String],
    presented: &PresentedSnapshot,
    id: sim::ClientId,
) -> Result<([f32; 3], [f32; 3]), String> {
    if args.len() < 3 || args.len() > 5 {
        return Err("usage: move <x> <y> <z> [yaw] [pitch]".into());
    }
    let parse = |s: &str| {
        s.parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("move: not a finite number `{s}`"))
    };
    let origin = [parse(&args[0])?, parse(&args[1])?, parse(&args[2])?];
    let current = presented
        .alive_player(id)
        .map(|ps| ps.viewangles)
        .unwrap_or([0.0, 0.0, 0.0]);
    let mut angles = current;
    if args.len() >= 4 {
        angles[1] = parse(&args[3])?;
    }
    if args.len() == 5 {
        angles[0] = parse(&args[4])?;
    }
    Ok((origin, angles))
}

fn parse_look(
    args: &[String],
    presented: &PresentedSnapshot,
    id: sim::ClientId,
) -> Result<([f32; 3], [f32; 3]), String> {
    if args.len() != 2 {
        return Err("usage: look <yaw> <pitch>".into());
    }
    let parse = |s: &str| {
        s.parse::<f32>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| format!("look: not a finite number `{s}`"))
    };
    let Some(ps) = presented.alive_player(id) else {
        return Err("look: not Alive — spawn a class first".into());
    };
    let mut angles = ps.viewangles;
    angles[1] = parse(&args[0])?;
    angles[0] = parse(&args[1])?;
    Ok((ps.origin, angles))
}

fn arm_wait_move(
    dispatch: &mut ConsoleDispatch,
    background: bool,
    client: sim::ClientId,
    origin: [f32; 3],
    angles: [f32; 3],
    verb: &str,
) {
    if background {
        diag::info!(Console, "{verb} &: async — FIFO not blocked");
        return;
    }
    dispatch.wait(WaitKind::Move(WaitMovePose {
        client,
        origin,
        angles,
    }));
}

pub(crate) fn presented_matches_move(presented: &PresentedSnapshot, pose: WaitMovePose) -> bool {
    let Some(ps) = presented.alive_player(pose.client) else {
        return false;
    };
    pose_matches_move(ps.origin, ps.viewangles, pose.origin, pose.angles)
}

fn pose_matches_move(
    have_origin: [f32; 3],
    have_angles: [f32; 3],
    want_origin: [f32; 3],
    want_angles: [f32; 3],
) -> bool {
    (have_origin[0] - want_origin[0]).abs() < 1.0
        && (have_origin[1] - want_origin[1]).abs() < 1.0
        && angle_abs_delta(have_angles[0], want_angles[0]) < 0.5
        && angle_abs_delta(have_angles[1], want_angles[1]) < 0.5
}

fn angle_abs_delta(a: f32, b: f32) -> f32 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d < -180.0 {
        d += 360.0;
    }
    d.abs()
}

fn parse_force_spawn(args: &[String]) -> Result<SpawnPick, String> {
    const USAGE: &str = "usage: force_spawn [random <seed> | at <x> <y> <z> [yaw]]";
    let num = |raw: &str| {
        raw.parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .ok_or_else(|| format!("{USAGE} (expected a finite number, got `{raw}`)"))
    };
    match args.first().map(String::as_str) {
        None => Ok(SpawnPick::Seeded(0)),
        Some("random") => {
            let [_, seed] = args else {
                return Err(USAGE.into());
            };
            seed.parse::<u64>()
                .map(SpawnPick::Seeded)
                .map_err(|_| format!("{USAGE} (got `{seed}`)"))
        }
        Some("at") if matches!(args.len(), 4 | 5) => Ok(SpawnPick::At {
            origin: [num(&args[1])?, num(&args[2])?, num(&args[3])?],
            yaw: args
                .get(4)
                .map(|text| num(text))
                .transpose()?
                .unwrap_or(0.0),
        }),
        Some(_) => Err(USAGE.into()),
    }
}
