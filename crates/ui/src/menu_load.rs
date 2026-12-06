use async_task::Task;
use futures_lite::future;

use asset_game::{LocalizeCatalog, load_localized_strings_for_zone};
use asset_transport::{
    GamesRoot, LoadProgress, find_runtime_common_mp, find_zone_file, list_mp_map_packs,
};
use assets::LoadingPreviewSource;
use frame::{AppScreen, FrameState, LaunchReport};
use render_scene::RenderSceneState;

use crate::UiState;
use crate::loading::{LoadingScreen, dismiss_loading_overlay};

type ResolveZoneOutput = (
    String,
    Result<std::path::PathBuf, String>,
    Result<std::path::PathBuf, String>,
    String,
);

fn launch_report(
    zone: String,
    common_mp: Result<std::path::PathBuf, String>,
    zone_ff: Result<std::path::PathBuf, String>,
) -> LaunchReport {
    LaunchReport::wrap(frame::LaunchReportValue {
        zone,
        common_mp,
        zone_ff,
        sim_gap: "map loading has not reached clipmap yet".into(),
        prediction_metrics: None,
        world_report: vec!["queued background zone walk".into()],
    })
}

fn resolve_zone(games: &asset_transport::GamesRoot, requested: &str) -> ResolveZoneOutput {
    let found = find_zone_file(games, requested);
    let requested_lc = requested.trim().to_ascii_lowercase();
    let (parsed_game, requested_stem) = asset_transport::split_zone_key(&requested_lc);
    let zone = found
        .as_ref()
        .ok()
        .map(|z| z.zone_name.clone())
        .unwrap_or_else(|| requested_stem.to_owned());
    let zone_ff = found
        .as_ref()
        .map(|z| z.path.clone())
        .map_err(|e| e.clone());
    let common_mp = match &zone_ff {
        Ok(path) => find_runtime_common_mp(games, path).map(|z| z.path),
        Err(e) => Err(e.clone()),
    };
    let game = parsed_game.or_else(|| {
        found
            .as_ref()
            .ok()
            .and_then(|z| asset_transport::zone_game_for_path(&z.path))
    });
    let title = asset_transport::map_load_title(&requested_lc, game);
    (zone, zone_ff, common_mp, title)
}

fn insert_loading_chrome(
    session: &mut session::SessionState,
    ui: &mut UiState,
    progress: LoadProgress,
    title: String,
    zone: &str,
    zone_ff: Result<std::path::PathBuf, String>,
    worlds: Vec<assets::LoadingWorld>,
    mode: sim::HostGameModeSelection,
) {
    diag::info!(Ui, "loading: map={zone} mode={}", mode.token());
    session.loading_screen = Some(
        LoadingScreen::new(progress, title, mode.display_name().to_owned())
            .with_worlds(worlds.iter().map(|world| world.title.clone()).collect()),
    );
    if let Ok(path) = zone_ff {
        ui.loading_preview_source = Some(LoadingPreviewSource {
            path,
            map_name: zone.to_owned(),
            more: worlds
                .into_iter()
                .skip(1)
                .filter_map(|world| Some((world.zone_ff?, world.zone)))
                .collect(),
        });
    }
}

fn show_screen(frame: &mut FrameState, ui: &mut UiState, destination: AppScreen) {
    ui.class_overlay_open.0 = false;
    frame.screen = destination;
}

pub(crate) fn begin_load_from_session(
    frame: &mut FrameState,
    session: &mut session::SessionState,
    ui: &mut UiState,
) {
    let Some(fact_zone) = frame
        .map_load_approved
        .read(&mut ui.map_load_approved_cursor)
        .last()
        .map(|fact| fact.zone.clone())
    else {
        return;
    };
    if !session.session_swap_request.load_pending() {
        return;
    }
    let Some(identity_ref) = frame.launch_identity.as_ref() else {
        return;
    };
    let games = asset_transport::GamesRoot(identity_ref.games_root.clone());
    let merged =
        assets::MergedMap::find(&identity_ref.artifacts, &fact_zone).and_then(Result::ok);
    let requested = merged
        .as_ref()
        .map_or(fact_zone.as_str(), assets::MergedMap::zone);
    let (zone, zone_ff, common_mp, mut loading_title) = resolve_zone(&games, requested);
    let worlds = match &merged {
        Some(merged) => {
            loading_title = merged.name.clone();
            merged.loading_worlds(&games)
        }
        None => Vec::new(),
    };
    if session
        .loading_screen
        .as_ref()
        .is_some_and(|s| s.title() == loading_title)
    {
        return;
    }
    let probe = launch_report(zone.clone(), common_mp, zone_ff.clone());
    let progress = session
        .load_runtime
        .request
        .as_ref()
        .map(|r| r.progress.clone())
        .unwrap_or_else(LoadProgress::default);

    if let Some(identity) = frame.launch_identity.as_mut() {
        identity.get_mut().zone = zone.clone();
    }
    if let Some(runtime) = frame.window.as_mut() {
        runtime.window.title = format!("iw4l — {zone}");
    }
    show_screen(frame, ui, AppScreen::Loading);
    frame.launch_report.set(probe);
    let mode = session
        .host_game_mode_selection
        .unwrap_or_else(sim::HostGameModeSelection::launch_default);
    insert_loading_chrome(
        session,
        ui,
        progress,
        loading_title,
        &zone,
        zone_ff,
        worlds,
        mode,
    );
    diag::info!(Ui, "session: loading overlay `{zone}`");
}

pub(crate) fn restore_menu_on_return(
    frame: &mut FrameState,
    scene: &mut RenderSceneState,
    session: &mut session::SessionState,
    ui: &mut UiState,
) {
    if !frame
        .lifecycle_events
        .scope
        .read(&mut ui.scope_return_cursor)
        .any(|event| event.exited.is_some() && event.entered == Some(frame::MatchScope::Absent))
    {
        return;
    }
    show_screen(frame, ui, AppScreen::MainMenu);

    dismiss_loading_overlay(session, ui, &mut scene.cameras, false);
    if ui.menu_maps.0.is_empty()
        && let Some(identity) = frame.launch_identity.as_ref()
    {
        ui.menu_maps.0 =
            list_mp_map_packs(&asset_transport::GamesRoot(identity.games_root.clone()));
    }
    diag::info!(Ui, "session: main menu enabled");
    diag::lifecycle_boundary("menu_interactive", "");
}

#[derive(Default)]
pub struct MenuStringsRuntime {
    task: Option<Task<Option<LocalizeCatalog>>>,
}

impl MenuStringsRuntime {
    pub fn update(
        &mut self,
        frame: &FrameState,
        session: &mut session::SessionState,
        ui: &UiState,
    ) {
        let Some(loc) = session.frontend_content.as_ref() else {
            return;
        };
        if loc.strings.is_empty()
            && self.task.is_none()
            && !session.load_runtime.pending()
            && frame.lifecycle.scope != frame::MatchScope::Loading
            && let Some(root) = ui.ui_asset_root.0.clone()
        {
            self.task = Some(assets::spawn_load(async move {
                match load_localized_strings_for_zone(&GamesRoot(root), "iw4:code_post_gfx_mp") {
                    Ok(catalog) => Some(catalog),
                    Err(error) => {
                        diag::warn!(Ui, "menu: localize: {error}");
                        None
                    }
                }
            }));
        }
        let Some(task) = self.task.as_mut() else {
            return;
        };
        let Some(built) = future::block_on(future::poll_once(task)) else {
            return;
        };
        self.task = None;
        if let Some(built) = built {
            diag::info!(Ui, "menu: {} localize keys resident", built.len());
            if let Some(content) = session.frontend_content.as_mut() {
                content.strings = built;
            }
        }
    }
}

pub(crate) fn run_menu_load(
    frame: &mut FrameState,
    scene: &mut RenderSceneState,
    session: &mut session::SessionState,
    ui: &mut UiState,
) {
    begin_load_from_session(frame, session, ui);
    restore_menu_on_return(frame, scene, session, ui);
}
