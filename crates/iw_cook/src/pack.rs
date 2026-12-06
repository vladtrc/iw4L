//! Map pack admission and product recording, configured by the host before
//! starting any asset work. The transport owns the immutable mapping format.
use std::path::PathBuf;

pub fn configure_map_pack() -> Result<(), String> {
    if std::env::var_os("IW4L_PACK").is_none() && std::env::var_os("IW4L_COOK_PACK").is_none() && std::env::var_os("IW4L_PACK_DISABLE_AUTO").is_none() {
        let mut args = std::env::args_os().skip(1);
        while let Some(arg) = args.next() {
            if arg == "map" || arg == "serve" {
                if let Some(zone) = args.next().and_then(|arg| arg.into_string().ok())
                    && !zone.is_empty()
                    && zone.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b':'))
                {
                    let directory = std::env::var_os("IW4L_PACK_DIR").map(PathBuf::from)
                        .unwrap_or_else(|| PathBuf::from("iw4l-artifacts/packs"));
                    let path = directory.join(format!("{}.iwpack", zone.replace(':', "-")));
                    if path.is_file() {
                        asset_transport::iwpack::configure_default_pack(path)?;
                    }
                }
                break;
            }
        }
    }
    asset_transport::iwpack::validate_selection()?;
    if let Some(path) = std::env::var_os("IW4L_COOK_PACK") {
        asset_transport::iwpack::begin_recording(PathBuf::from(path))?;
    }
    Ok(())
}
