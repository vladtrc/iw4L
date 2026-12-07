use std::path::PathBuf;

use asset_transport::{ensure_artifacts_dir, games_root};

const LICENSES: [(&str, &str); 4] = [
    ("LICENSE", include_str!("../../../LICENSE")),
    ("NOTICE", include_str!("../../../NOTICE")),
    bootstrap::FONT_LICENSE,
    (
        "THIRD-PARTY-LICENSES.txt",
        include_str!("../../../THIRD-PARTY-LICENSES.txt"),
    ),
];

fn main() {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "verify-pack") {
        if let Err(error) = verify_pack() {
            eprintln!("verify-pack: {error}");
            std::process::exit(1);
        }
        return;
    }
    bootstrap::initialize_runtime();
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "licenses")
    {
        for (name, text) in LICENSES {
            println!("==> {name} <==\n\n{text}\n");
        }
        return;
    }
    prepare_process_root().unwrap_or_else(|e| {
        diag::exit_launch_error(&e);
    });
    let artifacts = ensure_artifacts_dir().unwrap_or_else(|e| diag::exit_launch_error(&e));
    announce_log(diag::init_log(&artifacts));
    bootstrap::configure_map_pack().unwrap_or_else(|e| diag::exit_launch_error(&e));
    let games = games_root().unwrap_or_else(|e| diag::exit_launch_error(&e));
    let mut args = match updater::startup(&games.0, &artifacts)
        .unwrap_or_else(|e| diag::exit_launch_error(&e))
    {
        Some(args) => args,
        None => return,
    };
    if args.is_empty() {
        args.push("menu".into());
    }
    bootstrap::run_manifest::arm();
    let (mode, cheats) = bootstrap::parse_cli(
        args.into_iter()
            .map(|arg| arg.to_string_lossy().into_owned()),
    )
    .unwrap_or_else(|e| diag::exit_launch_error(&e));
    bootstrap::launch(games, artifacts, mode, cheats);
    asset_transport::iwpack::finish_recording().unwrap_or_else(|e| diag::exit_launch_error(&e));
}

fn verify_pack() -> Result<(), String> {
    let mut args = std::env::args_os().skip(2);
    let path = args.next().map(PathBuf::from).ok_or("expected one pack path")?;
    if args.next().is_some() {
        return Err("expected one pack path".into());
    }
    let pack = asset_transport::iwpack::IwPack::open(&path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    pack.verify_all()?;
    println!("verified {} ({} products)", path.display(), pack.len());
    Ok(())
}

fn prepare_process_root() -> Result<(), String> {
    #[cfg(windows)]
    {
        let exe =
            std::env::current_exe().map_err(|error| format!("cannot locate iw4l.exe: {error}"))?;
        let root = exe
            .parent()
            .ok_or_else(|| format!("iw4l.exe has no parent directory: {}", exe.display()))?;
        std::env::set_current_dir(root).map_err(|error| {
            format!(
                "cannot enter launcher directory {}: {error}",
                root.display()
            )
        })?;
    }
    Ok(())
}

fn announce_log(path: PathBuf) {
    diag::announce_log_stdout(&path, diag::latest_log_path().as_deref());
    diag::info!(Launch, "log: {}", path.display());
}
