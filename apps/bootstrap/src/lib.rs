pub mod args;
mod engine_state;
mod frame_owner;
mod frame_schedule;
mod launch;
mod native_controllers;
mod native_render_worker;
mod native_window;
pub mod run_manifest;
mod showcase;

pub use args::{LaunchMode, parse_cli};
pub use assets::pack::CookFamilies;
pub use assets::pack::install_pack_builder;
pub use engine_state::EngineState;
pub use launch::launch;
pub fn configure_map_pack(
    artifacts: &std::path::Path,
    build: impl FnOnce(&str, &std::path::Path, &CookFamilies) -> Result<(), String>,
) -> Result<(), String> {
    assets::pack::configure_map_pack(&args::startup_pack_zone(), artifacts, build)
}

pub fn cook_map_products(
    zone: &str,
    target: std::path::PathBuf,
    artifacts: &std::path::Path,
    families: CookFamilies,
) -> Result<usize, String> {
    futures_lite::future::block_on(assets::pack::cook_map_products(
        zone,
        target,
        console::stored_game_folders(artifacts),
        families,
    ))
}

/// Assemble the selected families and platform services once per process.
pub fn initialize_runtime() {
    static INITIALIZE: std::sync::Once = std::sync::Once::new();
    INITIALIZE.call_once(|| {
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
        frame::install_showcase_classes(showcase::SHOWCASE).expect("install showcase classes");
        #[cfg(feature = "arena-brains")]
        iw4l_arena_brains::register_all();
        asset_transport::install_games_provider(desktop::DesktopGamesProvider)
            .expect("install desktop games provider");
    });
}

pub const FONT_LICENSE: (&str, &str) = ("OFL-OpenMono.txt", ui::FONT_LICENSE);
