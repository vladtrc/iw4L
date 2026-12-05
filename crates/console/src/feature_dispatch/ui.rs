use frame::FrameState;
use net::NetState;

use crate::{ConsoleCommand, ConsoleDomain};

use super::state_dump::write_state_dump;

pub(crate) fn route_ui_commands(
    commands: &[ConsoleCommand],
    frame: &mut FrameState,
    net: &NetState,
    hud: &hud::HudState,
    console: &mut ConsoleDomain,
) {
    let menus = hud.menu_state();

    for cmd in commands {
        match cmd.name.as_str() {
            "ui" => match cmd.args.as_slice() {
                [] => console.echo_line(format!("ui = {}", if frame.ui_draw.0 { 1 } else { 0 })),
                [value] if value == "0" || value.eq_ignore_ascii_case("off") => {
                    frame.ui_draw.0 = false;
                    console.echo_line("ui 0");
                }
                [value] if value == "1" || value.eq_ignore_ascii_case("on") => {
                    frame.ui_draw.0 = true;
                    console.echo_line("ui 1");
                }
                _ => console.echo_line("usage: ui [0|1]"),
            },

            "thirdperson" | "cg_thirdPerson" => {
                let current = frame.settings.get().third_person;
                let next = match cmd.args.as_slice() {
                    [] => Some(!current),
                    [value] if value.eq_ignore_ascii_case("toggle") => Some(!current),
                    [value] if value == "1" || value.eq_ignore_ascii_case("on") => Some(true),
                    [value] if value == "0" || value.eq_ignore_ascii_case("off") => Some(false),
                    _ => None,
                };
                if let Some(next) = next {
                    let settings = frame.settings.get_mut();
                    settings.third_person = next;
                    settings.touch();
                    console.echo_line(format!("thirdperson {}", u8::from(next)));
                } else {
                    console.echo_line("usage: thirdperson [0|1|toggle]");
                }
            }
            "togglemenu" => {
                frame.ui_menu_request.write(frame::UiMenuRequest::Toggle);
            }
            "openmenu" | "closemenu" => match cmd.args.as_slice() {
                [name] => {
                    frame.ui_menu_request.write(if cmd.name == "openmenu" {
                        frame::UiMenuRequest::Open(name.clone())
                    } else {
                        frame::UiMenuRequest::Close(name.clone())
                    });
                }
                _ => console.echo_line(format!("usage: {} <menu>", cmd.name)),
            },
            "menutext" => {
                frame
                    .ui_menu_request
                    .write(frame::UiMenuRequest::Text(cmd.args.join(" ")));
            }
            "menukey" => {
                let key = match cmd.args.first().map(|a| a.to_ascii_lowercase()).as_deref() {
                    Some("escape") => Some(frame::UiMenuKey::Escape),
                    Some("enter") => Some(frame::UiMenuKey::Enter),
                    Some("up") => Some(frame::UiMenuKey::Up),
                    Some("down") => Some(frame::UiMenuKey::Down),
                    Some("left") => Some(frame::UiMenuKey::Left),
                    Some("right") => Some(frame::UiMenuKey::Right),
                    Some("home") => Some(frame::UiMenuKey::Home),
                    Some("end") => Some(frame::UiMenuKey::End),
                    Some("backspace") => Some(frame::UiMenuKey::Backspace),
                    Some("delete") => Some(frame::UiMenuKey::Delete),
                    _ => None,
                };
                match key {
                    Some(key) => {
                        frame.ui_menu_request.write(frame::UiMenuRequest::Key(key));
                    }
                    None => console.echo_line(
                        "usage: menukey escape|enter|up|down|left|right|home|end|backspace|delete",
                    ),
                }
            }

            "menu" => match parse_menu_args(&cmd.args) {
                Err(msg) => console.echo_line(msg),
                Ok(MenuVerb::Status) => {
                    console.echo_line(format!(
                        "menu: stack=[{}] focus={:?}",
                        menus.open_names().join(","),
                        menus.focused_item()
                    ));
                }
                Ok(MenuVerb::Dump) => match write_state_dump(frame, net, "menu", None) {
                    Ok(path) => console.echo_line(format!("menu dump: wrote {}", path.display())),
                    Err(error) => console.echo_line(format!("menu dump: {error}")),
                },
                Ok(MenuVerb::Open(name)) => {
                    frame.ui_menu_request.write(frame::UiMenuRequest::Open(name));
                }
                Ok(MenuVerb::Nav(dir)) => {
                    let key = match dir.as_str() {
                        "up" => frame::UiMenuKey::Up,
                        "down" => frame::UiMenuKey::Down,
                        _ => continue,
                    };
                    frame.ui_menu_request.write(frame::UiMenuRequest::Key(key));
                }
                Ok(MenuVerb::Accept) => {
                    frame
                        .ui_menu_request
                        .write(frame::UiMenuRequest::Key(frame::UiMenuKey::Enter));
                }
                Ok(MenuVerb::Back) => {
                    frame
                        .ui_menu_request
                        .write(frame::UiMenuRequest::Key(frame::UiMenuKey::Escape));
                }
            },
            _ => {}
        }
    }
}

const MENU_USAGE: &str = "usage: menu [open <screen> | nav up|down | accept | back | dump]";

#[derive(Debug, PartialEq)]
enum MenuVerb {
    Status,
    Dump,
    Open(String),
    Nav(String),
    Accept,
    Back,
}

fn parse_menu_args(args: &[String]) -> Result<MenuVerb, String> {
    let sub = args.first().map(String::as_str).unwrap_or("");
    match sub {
        "" => Ok(MenuVerb::Status),
        "dump" => {
            if args.len() != 1 {
                return Err("usage: menu dump".into());
            }
            Ok(MenuVerb::Dump)
        }
        "open" => {
            let name = args
                .get(1)
                .cloned()
                .ok_or_else(|| "usage: menu open <screen>".to_owned())?;
            if args.len() != 2 {
                return Err("usage: menu open <screen>".into());
            }
            Ok(MenuVerb::Open(name))
        }
        "nav" => {
            let dir = args.get(1).map(String::as_str).unwrap_or("");
            match dir {
                "up" | "down" if args.len() == 2 => Ok(MenuVerb::Nav(dir.to_owned())),
                _ => Err("usage: menu nav up|down".into()),
            }
        }
        "accept" if args.len() == 1 => Ok(MenuVerb::Accept),
        "back" if args.len() == 1 => Ok(MenuVerb::Back),
        "accept" | "back" => Err(MENU_USAGE.into()),
        _ => Err(MENU_USAGE.into()),
    }
}
