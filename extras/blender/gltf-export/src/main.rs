mod gltf_export;

use std::path::PathBuf;

use asset_transport::{
    LoadProgress, ensure_artifacts_dir, find_runtime_common_mp, find_zone_file, games_root,
};
use assets::NamespaceTrees;

fn fatal(message: &str) -> ! {
    diag::exit_launch_error(message)
}

fn initialize_families() {
    game_family::install(&[
        &game_family::Iw4Family,
        #[cfg(feature = "iw5")]
        &ext_iw5::Family,
        #[cfg(feature = "t5")]
        &ext_t5::Family,
        #[cfg(feature = "t6")]
        &ext_t6::Family,
    ])
    .expect("install game families");
    asset_transport::install_games_provider(desktop::DesktopGamesProvider)
        .expect("install desktop games provider");
}

fn main() {
    initialize_families();
    let mut args = std::env::args().skip(1);
    let zone_arg = match (args.next(), args.next()) {
        (Some(arg), None) if arg == "--help" || arg == "-h" => {
            println!("usage: iw4l-gltf-export <zone>");
            return;
        }
        (Some(zone), None) => zone,
        _ => fatal("usage: iw4l-gltf-export <zone>"),
    };

    let artifacts: PathBuf = ensure_artifacts_dir().unwrap_or_else(|e| fatal(&e));
    let games = games_root().unwrap_or_else(|e| fatal(&e));

    let merged = assets::MergedMap::find(&artifacts, &zone_arg)
        .transpose()
        .unwrap_or_else(|error| fatal(&format!("export-gltf: {error}")));
    let zone = merged
        .as_ref()
        .map_or(zone_arg.as_str(), |scene| scene.zone());
    let found = find_zone_file(&games, zone)
        .unwrap_or_else(|error| fatal(&format!("export-gltf: {error}")));
    let common_mp = find_runtime_common_mp(&games, &found.path).map(|zone| zone.path);
    let atlas = assets::session_load::atlas_load(Some(&games), merged.as_ref());

    let trees = NamespaceTrees::discover(&games);
    let inventory = net::content_inventory(trees.present().map(|(id, _)| id.as_str()));
    let families = frame::AssetFamilies::from_inventory(&inventory, &frame::UiMenuDvars::default())
        .unwrap_or_else(|error| fatal(&error));

    let prepared =
        match futures_lite::future::block_on(assets::session_load::load_prepared_match_with_atlas(
            Ok(found.path),
            common_mp,
            LoadProgress::default(),
            families,
            atlas,
            None,
            Some(games),
            zone,
        )) {
            assets::MatchLoadOutcome::Ready(prepared) => *prepared,
            assets::MatchLoadOutcome::Canceled => fatal("export-gltf: map walk canceled"),
            assets::MatchLoadOutcome::Refused(reason) => {
                fatal(&format!("export-gltf: map walk refused: {reason}"))
            }
        };

    if let Some(directory) = std::env::var_os("IW4L_FILM_MATERIALS") {
        gltf_export::export_film_materials(&prepared, std::path::Path::new(&directory))
            .unwrap_or_else(|error| fatal(&format!("export-gltf materials: {error}")));
    }

    let summary = if let Some(scene) = merged {
        gltf_export::export_prepared_scene_gltf(&artifacts, &scene.name, &prepared)
    } else {
        gltf_export::export_prepared_world_gltf(
            &artifacts,
            &found.zone_name,
            prepared.world,
            &prepared.materials,
        )
    }
    .unwrap_or_else(|error| fatal(&format!("export-gltf: {error}")));

    diag::announce_stdout(&summary.scene.display().to_string());
    diag::announce_stdout(&summary.report_line());
}
