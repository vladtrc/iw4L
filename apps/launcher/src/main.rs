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
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "verify-pack")
    {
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
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "cook-products")
    {
        if let Err(error) = cook_products(&artifacts) {
            diag::exit_launch_error(&error);
        }
        return;
    }
    bootstrap::install_pack_builder(cook_missing_pack)
        .unwrap_or_else(|e| diag::exit_launch_error(&e));
    bootstrap::configure_map_pack(&artifacts, |zone, target, families| {
        cook_missing_pack(
            zone,
            target,
            families,
            &asset_transport::LoadProgress::new(),
        )
    })
    .unwrap_or_else(|e| diag::exit_launch_error(&e));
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
}

fn cook_missing_pack(
    zone: &str,
    target: &std::path::Path,
    families: &bootstrap::CookFamilies,
    progress: &asset_transport::LoadProgress,
) -> Result<(), String> {
    let executable = std::env::current_exe().map_err(|e| format!("locate CPU cooker: {e}"))?;
    let mut command = std::process::Command::new(executable);
    command.args(["cook-products", zone]).arg(target);
    if let Some((flag, value)) = families.cli_argument() {
        command.arg(flag).arg(value);
    }
    let mut child = command
        .env_remove("IW4L_PACK")
        .env_remove("IW4L_PACK_STRICT")
        .env_remove("IW4L_LOG")
        .spawn()
        .map_err(|e| format!("start CPU cooker: {e}"))?;
    loop {
        if progress.is_canceled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("CPU cooker canceled".into());
        }
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("CPU cooker exited {status}")),
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("wait for CPU cooker: {error}"));
            }
        }
    }
}

fn cook_products(artifacts: &std::path::Path) -> Result<(), String> {
    let mut args = std::env::args_os().skip(2);
    let zone = args
        .next()
        .and_then(|arg| arg.into_string().ok())
        .ok_or("expected map name")?;
    let target = args
        .next()
        .map(PathBuf::from)
        .ok_or("expected output pack path")?;
    let families = match args.next() {
        None => bootstrap::CookFamilies::from_environment()?,
        Some(flag) if flag == "--families" || flag == "--family-overrides" => {
            let value = args
                .next()
                .and_then(|arg| arg.into_string().ok())
                .ok_or("expected family policy")?;
            if flag == "--families" {
                bootstrap::CookFamilies::parse_exact(&value)?
            } else {
                bootstrap::CookFamilies::parse_overrides(&value)?
            }
        }
        _ => {
            return Err(
                "usage: cook-products MAP PATH [--families LIST | --family-overrides LIST]".into(),
            );
        }
    };
    if args.next().is_some() {
        return Err("unexpected cooker argument".into());
    }
    let count = bootstrap::cook_map_products(&zone, target.clone(), artifacts, families)?;
    println!("cooked {} ({count} products)", target.display());
    Ok(())
}

fn verify_pack() -> Result<(), String> {
    let mut args = std::env::args_os().skip(2);
    let path = args
        .next()
        .map(PathBuf::from)
        .ok_or("expected one pack path")?;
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
