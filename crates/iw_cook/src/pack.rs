//! Map pack admission. The host stages a target pack for discovery, then
//! activates it only after the previous load has retired.
use asset_transport::iwpack::{self, PackSelection};
use std::path::PathBuf;

pub fn selection_for_map(zone: &str) -> Result<PackSelection, String> {
    let selected = if let Some(path) = std::env::var_os("IW4L_PACK") {
        PackSelection::open(PathBuf::from(path))?
    } else if std::env::var_os("IW4L_COOK_PACK").is_some()
        || iwpack::recording()
        || std::env::var_os("IW4L_PACK_DISABLE_AUTO").is_some()
    {
        PackSelection::default()
    } else {
        let zone = zone.to_ascii_lowercase();
        if !zone.is_empty() && zone.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b':')) {
            let directory = std::env::var_os("IW4L_PACK_DIR").map(PathBuf::from)
                .unwrap_or_else(|| asset_transport::ensure_artifacts_dir().unwrap_or_else(|_| PathBuf::from("iw4l-artifacts")).join("packs"));
            let mut candidates = vec![directory.join(format!("{}.iwpack", zone.replace(':', "-")))];
            if let Some(bare) = zone.strip_prefix("iw4:") {
                candidates.push(directory.join(format!("{bare}.iwpack")));
            }
            if let Some(path) = candidates.into_iter().find(|path| path.is_file()) {
                PackSelection::open(path)?
            } else {
                PackSelection::default()
            }
        } else {
            PackSelection::default()
        }
    };
    selected.validate().map_err(|error| format!("{error} for map {zone}"))?;
    if !zone.is_empty() && selected.path().is_none() {
        diag::info!(Zone, "iwpack: no selected pack for {zone}; source mode");
    }
    Ok(selected)
}

pub fn configure_map_pack() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let mut zone = String::new();
    while let Some(arg) = args.next() {
        if arg == "map" || arg == "serve" {
            zone = args.next().and_then(|arg| arg.into_string().ok()).unwrap_or_default();
            break;
        }
    }
    let selection = selection_for_map(&zone)?;
    if !iwpack::try_activate(&selection) {
        return Err("cannot configure iwpack while asset loads are active".into());
    }
    if let Some(path) = std::env::var_os("IW4L_COOK_PACK") {
        iwpack::begin_recording(PathBuf::from(path))?;
    }
    Ok(())
}

/// Automatic packs do not own the frontend shell. A source-mode shell can
/// prepare after old loads retire.
pub fn try_activate_shell() -> bool {
    // Shell CAC is a native-only source walk until it has its own cooked
    // product. Never run it under a pinned/strict map pack.
    if std::env::var_os("IW4L_PACK").is_some() || iwpack::strict_requested() {
        return false;
    }
    iwpack::try_activate(&PackSelection::default())
}
