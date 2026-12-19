use bots::{BotAddRequest, BotTpRequest, BotTpTarget, BotTpWhere, BotsState};
use net::NetState;
use render_frontend::presentation_anim::RenderAnimState;
use sim::{ClientAction, ClientId};

use crate::{ConsoleCommand, ConsoleDomain};

mod capture;
mod clip_inputs;
mod echo;
pub(crate) mod film;
mod hitvol;
mod process;
mod replay;
mod session;
mod sound;
mod state_dump;
mod ui;

pub(crate) use capture::route_capture_commands;
pub(crate) use echo::ConsoleEcho;
pub(crate) use film::drive_film_render;
pub use process::{ConsoleTailRuntime, finish_exit};
pub(crate) use replay::route_replay_commands;
pub(crate) use session::route_session_commands;
pub(crate) use sound::route_sound_commands;
pub(crate) use state_dump::route_state_dump_commands;
pub(crate) use ui::route_ui_commands;

pub(crate) fn route_debug_feature_commands(
    commands: &[ConsoleCommand],
    net: &mut NetState,
    bots: &mut BotsState,
    hud: &mut hud::HudState,
    anim: &mut RenderAnimState,
    session: &::session::SessionState,
    console: &mut ConsoleDomain,
) {
    let weapons = session.prepared_weapons.as_ref().map(|w| w.get());

    for cmd in commands {
        match cmd.name.as_str() {
            "bot" => match parse_bot_args(&cmd.args) {
                Err(msg) => console.echo_line(msg),
                Ok(BotVerb::Hold(_) | BotVerb::Tp(_) | BotVerb::Fire(_) | BotVerb::Give { .. })
                    if net
                        .authority_world
                        .as_ref()
                        .is_some_and(|a| !a.0.cheats_enabled()) =>
                {
                    console.echo_line("bot: cheats are off");
                }
                Ok(BotVerb::Add {
                    count,
                    brain,
                    name,
                    class,
                }) => {
                    if let Some(ref b) = brain
                        && bots::resolve_brain_id(b).is_none()
                    {
                        console.echo_line(format!(
                            "bot add: unknown brain `{b}` (available: {})",
                            bots::brain_ids().join(", ")
                        ));
                        continue;
                    }
                    bots.add_queue.push_configured(BotAddRequest {
                        count,
                        dummy: false,
                        side: None,
                        brain: brain.clone(),
                        name: name.clone(),
                        class: class.clone(),
                    });
                    console.echo_line(format!(
                        "bot: queued add {count} (brain={})",
                        brain.as_deref().unwrap_or(bots::DEFAULT_BRAIN)
                    ));
                }
                Ok(BotVerb::Brains) => {
                    for spec in bots::registered_brains() {
                        let line = format!("bot brain: {} — {}", spec.id, spec.summary);
                        println!("{line}");
                        console.echo_line(line);
                    }
                }
                Ok(BotVerb::Class(preset)) => {
                    bots.roster.locked_class = preset.clone();
                    match preset {
                        Some(name) => {
                            console.echo_line(format!("bot class: locked to `{name}`"));
                        }
                        None => {
                            console.echo_line("bot class: unlocked (random showcase classes)");
                        }
                    }
                }
                Ok(BotVerb::Stats) => {
                    let Some(authority) = net.authority_world.as_ref() else {
                        console.echo_line("bot stats: no authority world");
                        continue;
                    };
                    let scoreboard = authority.0.clients_scoreboard();
                    let snapshot = authority
                        .0
                        .snapshot(sim::Tick(net.authority_clock.tick.saturating_sub(1)));
                    let mut entries = Vec::new();
                    for bot in &bots.roster.bots {
                        let row = scoreboard
                            .iter()
                            .find(|(id, _)| *id == bot.id)
                            .map(|(_, state)| state.clone())
                            .unwrap_or_default();
                        entries.push(serde_json::json!({
                            "client_id": bot.id.0,
                            "name": bot.name,
                            "brain": bot.brain_id,
                            "score": row.score,
                            "kills": row.kills,
                            "deaths": row.deaths,
                        }));
                    }
                    let summary = serde_json::json!({
                        "phase": format!("{:?}", authority.0.phase()),
                        "tick": net.authority_clock.tick,
                        "time_ms": net.authority_clock.time_ms,
                        "score_limit": snapshot.meta.score_limit,
                        "bots": entries,
                    });
                    let summary_str = summary.to_string();
                    bots.telemetry.record_summary_json(&summary_str);
                    let line = format!("ARENA_STATS {summary_str}");
                    println!("{line}");
                    diag::info!(Sim, "{line}");
                    console.echo_line(line);
                }
                Ok(BotVerb::Kick(id)) => {
                    if let Some(authority) = net.authority_world.as_mut()
                        && bots.roster.is_bot(id)
                    {
                        bots.roster.bots.retain(|bot| bot.id != id);
                        authority.0.retire_client(id);
                        console.echo_line(format!("bot: disconnected {}", id.0));
                    } else {
                        console.echo_line("bot kick: no such local bot");
                    }
                }
                Ok(BotVerb::Dummy(n)) => {
                    bots.add_queue.push_dummy(n);
                    console.echo_line(format!("bot: queued dummy {n}"));
                }
                Ok(BotVerb::DummySide(n, side)) => {
                    bots.add_queue.push_dummy_side(n, side);
                    console.echo_line(format!("bot: queued {n} dummies on {side:?} side"));
                }
                Ok(BotVerb::Hold(on)) => {
                    bots.hold.0 = on;
                    console.echo_line(format!("bot: hold {}", if on { "on" } else { "off" }));
                }
                Ok(BotVerb::Tp(request)) => {
                    bots.tp_queue.push(request);
                    console.echo_line("bot: queued tp");
                }
                Ok(BotVerb::Fire(target)) => {
                    bots.fire_queue.push(target);
                    console.echo_line("bot: queued fire");
                }
                Ok(BotVerb::Give {
                    id,
                    weapon,
                    attachments,
                }) => {
                    let Some(weapons) = weapons else {
                        console.echo_line("bot give: weapon catalog not loaded");
                        continue;
                    };
                    if !bots.roster.is_bot(id) {
                        console.echo_line(format!("bot give: {id:?} is not a bot"));
                        continue;
                    }
                    let (camo, attachments) = crate::weapon_dispatch::split_camo(&attachments);
                    match crate::weapon_dispatch::resolve_give_id(
                        weapons.registry(),
                        &weapon,
                        &attachments,
                    )
                    .and_then(|weapon_id| {
                        let model = camo.map_or(Ok(0), |camo| {
                            crate::weapon_dispatch::camo_slot(weapons.registry(), weapon_id, camo)
                        })?;
                        Ok((weapon_id, model))
                    }) {
                        Ok((weapon_id, model)) => {
                            if let Err(error) = net.action_inbox.push(
                                id,
                                ClientAction::GiveWeapon {
                                    weapon: weapon_id,
                                    model,
                                },
                            ) {
                                console.echo_line(format!("bot give: {error}"));
                                continue;
                            }
                            console.echo_line(format!(
                                "bot give: queued {} id={weapon_id} on {}",
                                weapons.registry().configuration_label(weapon_id),
                                id.0
                            ));
                        }
                        Err(msg) => console.echo_line(format!("bot give: {msg}")),
                    }
                }
            },
            "hurt" => {
                anim.pending_view_hurt.0 = anim.pending_view_hurt.0.saturating_add(1);
                console.echo_line("hurt: queued undirected view punch (255/255 count=1)");
            }
            "splash" => match cmd.args.as_slice() {
                [] => console.echo_line(
                    "usage: splash <key> [optionalNumber] — splash slot 0 (mp/splashTable.csv)",
                ),
                [key, rest @ ..] => {
                    let optional = rest
                        .first()
                        .and_then(|s| s.parse::<i32>().ok())
                        .unwrap_or(0);
                    hud.pending_splash.key = Some(key.clone());
                    hud.pending_splash.optional_number = optional;
                    console.echo_line(format!(
                        "splash: queued `{key}` optional={optional} (slot 0)"
                    ));
                }
            },

            _ => {}
        }
    }
}

pub(crate) fn resume_lifecycle_commands(
    session: &mut ::session::SessionState,
    console: &mut ConsoleDomain,
) {
    if let Some(completed) = session.session_swap_request.take_completed() {
        match completed {
            ::session::SessionSwapResult::Failed { zone, error } => {
                console.dispatch.release();
                console.echo_line(format!("map: `{zone}` failed: {error}"));
            }
            _ => console.dispatch.session_completed(),
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct DebugPosOverlay(pub bool);

pub fn register_feature_commands(registry: &mut crate::ConsoleRegistry, maps: &[String]) {
    if registry.resolve("map").is_none() {
        registry.register(
            crate::CommandSpec::new("map")
                .usage("map <zone> — tear down the current occupancy, then load a zone")
                .arg(crate::StaticCompleter::new(maps.iter().cloned())),
        );
    }
    for (name, usage) in [
        ("help", "help — list registered commands"),
        (
            "sound",
            "sound [family:]alias [count] — play a match alias through normal admission (up to 8192 requests)",
        ),
        ("say", "say <message> — public chat"),
        ("say_team", "say_team <message> — team chat"),
        ("chatmodepublic", "chatmodepublic — open public chat"),
        ("chatmodeteam", "chatmodeteam — open team chat"),
        ("clear", "clear — clear console scrollback"),
        (
            "screenshot",
            "screenshot [name [now]] — capture the backbuffer; `now` does not wait for the match to load",
        ),
        (
            "record",
            "record [name] — start a demo under iw4l-artifacts",
        ),
        ("stoprecord", "stoprecord — finish the open demo"),
        (
            "clip",
            "clip — save last ≤45s available to this client as iw4l-artifacts/clips/<ULID>/{clip.iw4ldemo, dump.txt} (always-on ring)",
        ),
        (
            "round_restart",
            "round_restart — restart the host's script round and retain match content (needs cheats)",
        ),
        (
            "map_restart",
            "map_restart — a new match on the current map; the map is loaded again, the common set is kept",
        ),
        (
            "checkpoint_load",
            "checkpoint_load — reload the local campaign's last committed memory checkpoint",
        ),
        (
            "disconnect",
            "disconnect — leave the session: tear the world down, leave the room, back to the main menu",
        ),
        (
            "demo",
            "demo <name> — tear down the current occupancy, then play iw4l-artifacts/demos/<name>.iw4ldemo or clips/<name>/clip.iw4ldemo",
        ),
        ("play", "play <name> — launcher alias of demo"),
        (
            "render",
            "render <demo|clip> [fps] — play a demo or clip on a fixed clock and encode it to iw4l-artifacts/renders/<name>.mp4 with ffmpeg (default 60 fps), then quit",
        ),
        (
            "exit",
            "exit — quit the process, abandoning unfinished screenshots",
        ),
        (
            "quit",
            "quit — quit the process, abandoning unfinished screenshots",
        ),
        (
            "finish_run",
            "finish_run — finish the run's screenshots, then quit",
        ),
        ("ui", "ui [0|1] — hide/show game UI; console Overlay stays"),
        (
            "thirdperson",
            "thirdperson [0|1|toggle] — switch the saved player camera view",
        ),
        (
            "cg_thirdPerson",
            "cg_thirdPerson [0|1|toggle] — switch the saved player camera view",
        ),
        (
            "togglemenu",
            "togglemenu — open the script main menu (g_scriptMainMenu), or escape the top menu",
        ),
        ("openmenu", "openmenu <menu> — open an in-game menuDef"),
        (
            "menutext",
            "menutext <text> — type into the active native menu field",
        ),
        (
            "closemenu",
            "closemenu <menu> — close an open in-game menuDef",
        ),
        (
            "menukey",
            "menukey escape|enter|up|down|left|right|home|end|backspace|delete — a key to the top in-game menu",
        ),
        (
            "dump",
            "dump [name] - atomically write the current authority + presented state to iw4l-artifacts/dumps/<timestamp>-<name>.txt (one shot; no history or timing)",
        ),
        (
            "hitvol",
            "hitvol — what the authority holds for a bullet to clip against: world tables, live player volumes, script-model clips, kit models",
        ),
        (
            "bot",
            "bot add [N] [brain=<id>] [name=<label>] [class=<preset>] | brains | class <preset|random> | stats | kick <id> | dummy [N] [enemy|friendly] | hold [on|off] | give <id> <weapon> [att...] [camo=<name>] | fire [all|<id>] | tp all|<id> above <h> | tp all|<id> <x> <y> <z>",
        ),
        (
            "menu",
            "menu [open <screen> | nav up|down | accept | back | dump] — shell surface; back/device remain typed gaps (S2/S4)",
        ),
        ("hurt", "hurt — stamp one undirected damage-feedback punch"),
        (
            "splash",
            "splash <key> [optionalNumber] — splash slot 0 from mp/splashTable.csv (one_shot_kill, longshot, capture, …)",
        ),
        (
            "wait",
            "wait [seconds|<n>t|world|spawn|torn|ambient|progression] — pause the console FIFO; <n>t = n authority ticks; world = scene.spawned; spawn = AppScreen::InGame; torn = match scope absent and scene.spawned false (after match retirement); ambient = MapAmbientBooted; progression = native account content ready",
        ),
    ] {
        if registry.resolve(name).is_none() {
            registry.register(crate::CommandSpec::new(name).usage(usage));
        }
    }
}

pub(crate) const BOT_USAGE: &str = "usage: bot add [N] [brain=<id>] [name=<label>] [class=<preset>] | brains | class <preset|random> | stats | kick <id> | dummy [N] [enemy|friendly] | hold [on|off] | give <id> <weapon> [att...] [camo=<name>] | fire [all|<id>] | tp all|<id> above <h> | tp all|<id> <x> <y> <z> [yaw] [pitch]";

#[derive(Debug, PartialEq)]
pub(crate) enum BotVerb {
    Add {
        count: u32,
        brain: Option<String>,
        name: Option<String>,
        class: Option<String>,
    },
    Brains,
    Class(Option<String>),
    Stats,
    Kick(ClientId),
    Dummy(u32),
    DummySide(u32, bots::BotSide),
    Hold(bool),
    Give {
        id: ClientId,
        weapon: String,
        attachments: Vec<String>,
    },
    Fire(BotTpTarget),
    Tp(BotTpRequest),
}

pub(crate) fn parse_bot_args(args: &[String]) -> Result<BotVerb, String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    match sub {
        "kick" if args.len() == 2 => args[1]
            .parse::<u32>()
            .map(|id| BotVerb::Kick(ClientId(id)))
            .map_err(|_| "usage: bot kick <id>".into()),
        "add" => {
            let mut count = 1u32;
            let mut brain = None;
            let mut name = None;
            let mut class = None;
            for (idx, arg) in args[1..].iter().enumerate() {
                if let Some(val) = arg.strip_prefix("brain=") {
                    brain = Some(val.to_owned());
                } else if let Some(val) = arg.strip_prefix("name=") {
                    name = Some(val.to_owned());
                } else if let Some(val) = arg.strip_prefix("class=") {
                    class = Some(val.to_owned());
                } else if idx == 0
                    && let Ok(n) = arg.parse::<u32>()
                {
                    count = n.clamp(1, 16);
                } else {
                    return Err(
                        "usage: bot add [N] [brain=<id>] [name=<label>] [class=<preset>]".into(),
                    );
                }
            }
            Ok(BotVerb::Add {
                count,
                brain,
                name,
                class,
            })
        }
        "brains" => Ok(BotVerb::Brains),
        "class" => match args.get(1).map(String::as_str) {
            Some("random") | Some("none") | Some("off") => Ok(BotVerb::Class(None)),
            Some(preset) => Ok(BotVerb::Class(Some(preset.to_owned()))),
            None => Err("usage: bot class <preset|random>".into()),
        },
        "stats" => Ok(BotVerb::Stats),
        "dummy" => {
            if args.len() > 3 {
                return Err("usage: bot dummy [N] [enemy|friendly]".into());
            }
            let n = args
                .get(1)
                .map(|s| s.parse::<u32>())
                .transpose()
                .map_err(|_| "usage: bot dummy [N]".to_owned())?
                .unwrap_or(1);
            if !(1..=16).contains(&n) {
                return Err("bot dummy: count must be 1..16".into());
            }
            match args.get(2).map(String::as_str) {
                None => Ok(BotVerb::Dummy(n)),
                Some("enemy") => Ok(BotVerb::DummySide(n, bots::BotSide::Enemy)),
                Some("friendly") => Ok(BotVerb::DummySide(n, bots::BotSide::Friendly)),
                _ => Err("usage: bot dummy [N] [enemy|friendly]".into()),
            }
        }
        "hold" => match args.get(1).map(String::as_str) {
            None | Some("on") | Some("1") => Ok(BotVerb::Hold(true)),
            Some("off") | Some("0") => Ok(BotVerb::Hold(false)),
            Some(other) => Err(format!("usage: bot hold [on|off] (got `{other}`)")),
        },
        "give" => {
            let usage = || "usage: bot give <id> <weapon> [attachment...]".to_owned();
            let id = args
                .get(1)
                .ok_or_else(usage)?
                .parse::<u32>()
                .map_err(|_| usage())?;
            let weapon = args.get(2).cloned().ok_or_else(usage)?;
            Ok(BotVerb::Give {
                id: ClientId(id),
                weapon,
                attachments: args[3..].to_vec(),
            })
        }
        "fire" => match args.get(1).map(String::as_str) {
            None | Some("all") => Ok(BotVerb::Fire(BotTpTarget::All)),
            Some(s) => {
                let id = s
                    .parse::<u32>()
                    .map_err(|_| "usage: bot fire [all|<id>]".to_owned())?;
                Ok(BotVerb::Fire(BotTpTarget::Id(ClientId(id))))
            }
        },
        "tp" => parse_bot_tp(&args[1..]),
        _ => Err(BOT_USAGE.into()),
    }
}

fn parse_bot_tp(args: &[String]) -> Result<BotVerb, String> {
    let target = match args.first().map(String::as_str) {
        Some("all") => BotTpTarget::All,
        Some(s) => {
            let id = s.parse::<u32>().map_err(|_| BOT_USAGE.to_owned())?;
            BotTpTarget::Id(sim::ClientId(id))
        }
        None => return Err(BOT_USAGE.into()),
    };
    let rest = &args[1..];
    if rest.first().map(String::as_str) == Some("above") {
        let height = rest
            .get(1)
            .ok_or_else(|| "usage: bot tp all|<id> above <h>".to_owned())
            .and_then(|text| parse_finite(text))?;
        return Ok(BotVerb::Tp(BotTpRequest {
            target,
            where_: BotTpWhere::Above { height },
        }));
    }
    if rest.len() < 3 || rest.len() > 5 {
        return Err(BOT_USAGE.into());
    }
    let origin = [
        parse_finite(&rest[0])?,
        parse_finite(&rest[1])?,
        parse_finite(&rest[2])?,
    ];
    let yaw = rest.get(3).map(|text| parse_finite(text)).transpose()?;
    let pitch = rest.get(4).map(|text| parse_finite(text)).transpose()?;
    Ok(BotVerb::Tp(BotTpRequest {
        target,
        where_: BotTpWhere::Absolute { origin, yaw, pitch },
    }))
}

fn parse_finite(s: &str) -> Result<f32, String> {
    s.parse::<f32>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("bot: not a finite number `{s}`"))
}
