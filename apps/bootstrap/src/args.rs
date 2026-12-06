#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchMode {
    Menu,
    Map(String),
    Serve(String),
    Play {
        name: String,
        zone_override: Option<String>,
    },
}

const NO_CHEATS_FLAG: &str = "--no-cheats";
const GAMETYPE_FLAG: &str = "--gametype";

pub fn parse_cli(
    args: impl Iterator<Item = String>,
) -> Result<(LaunchMode, sim::HostCheats), String> {
    let args = apply_gametype_flag(args.collect())?;
    let args = console::strip_cmds_flag(args.into_iter());
    let (args, no_cheats): (Vec<String>, Vec<String>) =
        args.into_iter().partition(|arg| arg != NO_CHEATS_FLAG);
    let mode = parse_launch_args(args.into_iter())?;
    Ok((mode, sim::HostCheats(no_cheats.is_empty())))
}

/// `--gametype <token>` is the host's game mode for this process (default `dm`).
fn apply_gametype_flag(args: Vec<String>) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut kind = None;
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let token = if arg == GAMETYPE_FLAG {
            iter.next()
                .ok_or_else(|| format!("usage: iw4l {GAMETYPE_FLAG} <token> ..."))?
        } else if let Some(token) = arg.strip_prefix(&(GAMETYPE_FLAG.to_owned() + "=")) {
            token.to_owned()
        } else {
            out.push(arg);
            continue;
        };
        kind = Some(
            sim::HostGameModeSelection::from_token(&token)
                .ok_or_else(|| format!("{GAMETYPE_FLAG} `{token}` names no known gametype"))?
                .kind(),
        );
    }
    if let Some(kind) = kind {
        sim::set_host_game_mode_kind(kind)?;
    }
    Ok(out)
}

const USAGE: &str = "usage: iw4l [--no-cheats] [--gametype <dm|dom|dd|...>] [--cmds '<script>'] map <zone> | serve <zone> | menu | play <demo>\n       iw4l --help";

pub fn parse_launch_args(mut args: impl Iterator<Item = String>) -> Result<LaunchMode, String> {
    match args.next().as_deref() {
        Some("--help") | Some("-h") => Err(USAGE.into()),
        Some("map") => {
            let Some(zone) = args.next().filter(|z| !z.is_empty()) else {
                return Err("usage: iw4l map <zone> [--cmds '<script>']".into());
            };
            let maps: Vec<_> = args.collect();
            if maps.is_empty() {
                Ok(LaunchMode::Map(zone))
            } else {
                Err("usage: iw4l map <zone>; generate scenes with iw4l-content connect-maps".into())
            }
        }
        Some("serve") => {
            let Some(zone) = args.next().filter(|z| !z.is_empty()) else {
                return Err("usage: iw4l serve <zone> [--cmds '<script>']".into());
            };
            Ok(LaunchMode::Serve(zone))
        }
        Some("menu") => {
            if args.next().is_some() {
                return Err("usage: iw4l menu [--cmds '<script>']".into());
            }
            Ok(LaunchMode::Menu)
        }
        Some("play") => parse_play_args(args),
        Some(other) => Err(format!(
            "unknown launch args starting with `{other}` — expected: map <zone> | serve <zone> | menu | play <demo> [--cmds '<script>']"
        )),
        None => Err(USAGE.into()),
    }
}

fn parse_play_args(args: impl Iterator<Item = String>) -> Result<LaunchMode, String> {
    let usage = "usage: iw4l play <demo> [--zone <zone>] [--cmds '<script>']";
    let mut name = None;
    let mut zone_override = None;
    let mut iter = args.peekable();
    while let Some(arg) = iter.next() {
        if arg == "--zone" {
            match iter.next() {
                Some(zone) if !zone.is_empty() && !zone.starts_with('-') => {
                    zone_override = Some(zone);
                }
                _ => return Err(usage.into()),
            }
            continue;
        }
        if let Some(zone) = arg.strip_prefix("--zone=") {
            if zone.is_empty() {
                return Err("empty --zone".into());
            }
            zone_override = Some(zone.to_owned());
            continue;
        }
        if arg.starts_with('-') {
            return Err(format!("unknown play flag `{arg}` — expected --zone"));
        }
        if name.is_some() {
            return Err(format!("{usage} (extra `{arg}`)"));
        }
        name = Some(replay::demo_stem(&arg).to_owned());
    }
    let Some(name) = name.filter(|n| !n.is_empty()) else {
        return Err(usage.into());
    };
    Ok(LaunchMode::Play {
        name,
        zone_override,
    })
}
