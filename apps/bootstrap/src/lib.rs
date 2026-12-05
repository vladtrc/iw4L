pub mod args;
mod engine_state;
mod frame_owner;
mod frame_schedule;
mod launch;
mod native_controllers;
mod native_exit;
mod native_frame_spans;
mod native_render_worker;
mod native_window;
mod plugins;
pub mod run_manifest;
mod showcase;

pub use args::{AcceptanceLaunch, LaunchMode, parse_cli};
pub use engine_state::EngineState;
pub use launch::launch;
pub use plugins::assemble_listen_engine;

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
        asset_transport::install_games_provider(desktop::DesktopGamesProvider)
            .expect("install desktop games provider");
    });
}

pub const FONT_LICENSE: (&str, &str) = ("OFL-OpenMono.txt", ui::FONT_LICENSE);

#[doc(hidden)]
pub use native_window::smoke_native_window;
