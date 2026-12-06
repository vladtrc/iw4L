use frame::window::Window;
use frame::window::WindowPlugin;
use gpu_core::colour::Rgba;
use render_scene::camera_state::ClearColor;
use std::path::PathBuf;

use asset_audio::load_mp_sound_bank;
use asset_game::{load_localized_strings_for_zone, load_ui_menu_catalog};
use asset_transport::{LoadProgress, find_runtime_common_mp, find_zone_file, list_mp_map_packs};
use assets::{
    LoadingPreviewSource, LoadingScreen, MatchLoadRequest, NamespaceSoundIwd, NamespaceTrees,
};
use frame::window::PresentMode;
use render::diag::acceptance::{
    ACCEPTANCE_HEIGHT, ACCEPTANCE_PRESENT_MODE, ACCEPTANCE_WIDTH, AcceptanceRun,
};
use render::diag::capture::CaptureRequest;
use replay::{Playback, ReplayPlayback};
use session::StartupCommands;
use ui::{
    AppScreen, ClassLoadoutCatalog, MenuMapList, UiAssetRoot, UiDraw,
};

use crate::args::{AcceptanceLaunch, LaunchMode};
use crate::engine_state::EngineState;
use crate::engine_state::{add_runtime_plugins, add_runtime_plugins_with_role};
use crate::run_manifest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Listen,
    Dedicated,
    Client,
    Replay,
}

fn adopt_shell_ui_images(state: &mut EngineState) {
    if state.session.prepared_weapons.is_some() {
        return;
    }
    if let Some(shell) = state.shell_ui_images.as_ref()
        && state
            .session
            .active_ui_images
            .as_ref()
            .is_none_or(|selected| selected.0.id() != shell.0.id())
    {
        state.session.active_ui_images = Some(assets::ActiveUiImages(shell.0.clone()));
    }
}

struct LaunchConfig {
    role: Role,
    zone: String,
    games_root: PathBuf,
    artifacts: PathBuf,
}

fn launch_report(
    zone: String,
    common_mp: Result<PathBuf, String>,
    zone_ff: Result<PathBuf, String>,
) -> frame::LaunchReport {
    frame::LaunchReport {
        zone,
        common_mp,
        zone_ff,
        sim_gap: "map loading has not reached clipmap yet".into(),
        prediction_metrics: None,
        world_report: vec!["queued background zone load".into()],
    }
}

pub(crate) struct ShellUiImages(asset_material::UiImagePublication);

pub(crate) struct ShellCommonTask {
    task: async_task::Task<assets::ShellCommon>,
    perk_table: Option<asset_game::CapturedStringTable>,
    started: std::time::Instant,
}

fn start_shell_common_prepare(state: &mut EngineState) {
    if state.frame.screen != AppScreen::MainMenu
        || state.shell_common_task.is_some()
        || state.shell_ui_images.is_some()
    {
        return;
    }
    let Some(identity) = state.frame.launch_identity.as_ref() else {
        return;
    };
    let Some(menus) = state.session.frontend_content.as_ref() else {
        return;
    };
    let games = asset_transport::GamesRoot(identity.games_root.clone());
    state.shell_common_task = Some(ShellCommonTask {
        task: assets::spawn_load(assets::load_shell_common(games)),
        perk_table: menus.menus.string_table("mp/perkTable.csv").cloned(),
        started: std::time::Instant::now(),
    });
    state.frame.frontend_content_loading = true;
}

fn register_shell_common_systems(state: &mut EngineState) {
    state.config.has_shell_common = true;
}

pub(crate) fn step_shell_common(state: &mut EngineState) {
    start_shell_common_prepare(state);
    install_class_catalog(state);
    adopt_shell_ui_images(state);
}

fn install_class_catalog(state: &mut EngineState) {
    use futures_lite::future;
    if state.frame.screen != AppScreen::MainMenu {
        return;
    }
    let Some(shell) = state.shell_common_task.as_mut() else {
        return;
    };
    let Some(common) = future::block_on(future::poll_once(&mut shell.task)) else {
        return;
    };
    let perk_table = shell.perk_table.clone();
    let started = shell.started;
    let Some(content) = state.session.frontend_content.as_mut() else {
        return;
    };
    let menus = &mut content.menus;
    let strings = &mut content.strings;
    for line in &common.report {
        diag::info!(Launch, "{line}");
    }
    let player_data = state.session.local_player_data.get_mut();
    match (
        common.player_schemas.get("mp/playerdata.def"),
        common.weapons.rank_progression(),
    ) {
        (Some(definitions), Ok(ranks)) => {
            if let Err(error) = player_data.install(
                definitions,
                ranks,
                state
                    .net
                    .local_account
                    .as_ref()
                    .and_then(|account| account.snapshot.as_ref()),
            ) {
                diag::warn!(Launch, "progression: cannot read account: {error:?}");
            }
        }
        (None, _) => diag::warn!(Launch, "progression: shell player data schema is missing"),
        (_, Err(error)) => diag::warn!(Launch, "progression: shell ranks unavailable: {error}"),
    }
    player_data.install_unlock_data(
        common
            .player_defaults_config
            .as_ref()
            .map(|config| sim::PlayerDataDefaults {
                config: config.clone(),
                class_names: std::array::from_fn(|index| {
                    let key = format!("CLASS_SLOT{}", index + 1);
                    common
                        .strings
                        .raw_text(&key)
                        .filter(|bytes| bytes.first().is_some_and(|byte| *byte != 0))
                        .map_or_else(|| key.into_bytes(), <[u8]>::to_vec)
                }),
            }),
        common
            .challenges
            .as_ref()
            .map(|table| sim::script::StringTable {
                columns: table.columns,
                rows: table.rows,
                cells: table.cells.clone(),
            }),
    );
    for (name, table) in [
        ("mp/ranktable.csv", common.weapons.shared_rank_table()),
        ("mp/rankicontable.csv", common.weapons.shared_rank_icons()),
    ] {
        if let Ok(table) = table {
            menus.insert_string_table(table.clone());
            player_data.install_rank_table(
                name,
                sim::script::StringTable {
                    columns: table.columns,
                    rows: table.rows,
                    cells: table.cells.clone(),
                },
            );
        }
    }
    state.ui.map_presentation = ui::frontend::maps::MapPresentation::from_tables(
        &common.tables,
        common.ui_images.clone(),
    );
    state.shell_ui_images = Some(ShellUiImages(common.ui_images));
    let mut class_catalog =
        ClassLoadoutCatalog::from_editor_catalog(std::sync::Arc::new(common.weapons))
            .with_weapon_tables(&common.tables);
    if let Some(table) = perk_table.as_ref() {
        class_catalog = class_catalog.with_perk_table(table);
    }
    diag::info!(
        Launch,
        "CAC menu: primary={} secondary={} lethal={} tactical={} excluded={} ({:.0}ms after the menu started)",
        class_catalog.primary.len(),
        class_catalog.secondary.len(),
        class_catalog.lethal.len(),
        class_catalog.tactical.len(),
        class_catalog.excluded.len(),
        started.elapsed().as_secs_f32() * 1000.0,
    );
    for (key, preview) in &mut class_catalog.previews {
        if key.contains('+')
            && asset_core::AssetKey::parse(key)
                .is_ok_and(|key| key.namespace == asset_core::FamilyId::IW4)
            && menus.material_images().contains_key(&preview.image)
        {
            preview.image = format!("iw4:material/{}", preview.image);
        }
    }
    strings.absorb(common.strings);
    state.ui.class_catalog.set(class_catalog);
    state.shell_common_task = None;
    drop(common.player_defaults_config);
    drop(common.challenges);
    drop(common.player_schemas);
    drop(common.tables);
    drop(common.report);
    drop(perk_table);
    diag::trim_allocator_memory();
    state.frame.frontend_content_loading = false;
}

fn launch_identity(config: &LaunchConfig) -> frame::LaunchIdentity {
    frame::LaunchIdentity {
        role_label: format!("{:?}", config.role),
        games_root: config.games_root.clone(),
        artifacts: config.artifacts.clone(),
        zone: config.zone.clone(),
    }
}

pub(crate) fn fatal(msg: &str) -> ! {
    diag::exit_launch_error(msg);
}

pub fn launch(
    games: asset_transport::GamesRoot,
    artifacts: PathBuf,
    mode: LaunchMode,
    acceptance: Option<AcceptanceLaunch>,
    cheats: sim::HostCheats,
) {
    crate::initialize_runtime();
    asset_transport::set_game_folders(console::stored_game_folders(&artifacts));
    let steam = desktop::link_steam_games(&games);
    diag::info!(Launch, "{}", asset_transport::games_root_report(&games));

    if let Some(plan) = crate::frame_owner::prefer_performance_cores() {
        assets::publish_process_cpus(plan.allowed.clone());
        diag::info!(
            Launch,
            "frame owner: cpus {:?} of {:?} allowed (performance cores {:?})",
            plan.chosen,
            plan.allowed,
            plan.performance
        );
    }
    match mode {
        LaunchMode::Menu => {
            if acceptance.is_some() {
                fatal(&format!(
                    "render acceptance requires `iw4l map <zone>` (not menu); maps: {}",
                    render::diag::acceptance::ACCEPTANCE_MAPS.join(", ")
                ));
            }
            run_menu(games, artifacts, cheats, &steam);
        }
        LaunchMode::Map(zone) => run_map(
            games,
            artifacts,
            zone,
            acceptance,
            Role::Listen,
            None,
            cheats,
        ),
        LaunchMode::Serve(zone) => {
            run_map(games, artifacts, zone, None, Role::Dedicated, None, cheats)
        }
        LaunchMode::ExportGltf(zone) => {
            if acceptance.is_some() {
                fatal("render acceptance is not available for export-gltf");
            }
            run_export_gltf(games, artifacts, zone);
        }
        LaunchMode::CheckScripts(zones) => {
            if acceptance.is_some() {
                fatal("render acceptance is not available for check-scripts");
            }
            run_check_scripts(games, zones);
        }
        LaunchMode::Play {
            name,
            zone_override,
        } => run_play(games, artifacts, name, zone_override, acceptance),
    }
}

fn run_check_scripts(games: asset_transport::GamesRoot, zones: Vec<String>) {
    struct Sources<'a>(&'a assets::ScriptSources);
    impl sim::script::SourceResolver for Sources<'_> {
        fn read(&self, module: &str) -> Result<String, String> {
            self.read_bytes(module)
                .map(|bytes| sim::script::decode_source(&bytes))
        }
        fn read_bytes(&self, module: &str) -> Result<Vec<u8>, String> {
            self.0.read(module)
        }
    }
    let version = asset_transport::zone_version(asset_core::FamilyId::IW4)
        .unwrap_or_else(|| fatal("IW4 family is not installed"));
    let mut scripts = assets::ScriptSources::default();
    let (roots, zones): (Vec<String>, Vec<String>) =
        zones.into_iter().partition(|arg| arg.contains('/'));
    for zone in &zones {
        let found = asset_transport::find_zone_file_version(&games, zone, version)
            .unwrap_or_else(|error| fatal(&format!("check-scripts: {error}")));
        let walked = assets::ScriptSources::walk_iw4_zone(&found.path)
            .unwrap_or_else(|error| fatal(&format!("check-scripts: {zone}: {error}")));
        println!("{zone}: {} scripts", walked.len());
        scripts.overlay(walked);
    }
    let roots: Vec<&str> = if roots.is_empty() {
        scripts.modules().collect()
    } else {
        roots.iter().map(String::as_str).collect()
    };
    let catalog = sim::script::Catalog::iw4_campaign();
    let mut failures =
        std::collections::BTreeMap::<String, std::collections::BTreeSet<String>>::new();
    let mut faults = std::collections::BTreeMap::<String, Vec<&str>>::new();
    for root in &roots {
        match sim::script::Program::unresolved(&Sources(&scripts), &[root], &catalog) {
            Ok(found) => {
                for (message, modules) in found {
                    failures.entry(message).or_default().extend(modules);
                }
            }
            Err(fault) => faults.entry(fault.to_string()).or_default().push(root),
        }
    }
    for (fault, reached_from) in &faults {
        println!(
            "parse: {fault}  [reached from {} roots]",
            reached_from.len()
        );
    }
    for (message, modules) in &failures {
        let first = modules.first().map_or("", String::as_str);
        println!("{message}  [{} modules, first {first}]", modules.len());
    }
    println!(
        "check-scripts: {} unresolved, {} parse faults across {} modules",
        failures.len(),
        faults.len(),
        roots.len()
    );
    std::process::exit(i32::from(!failures.is_empty() || !faults.is_empty()));
}

fn run_export_gltf(games: asset_transport::GamesRoot, artifacts: PathBuf, zone_arg: String) {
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

    let prepared =
        match futures_lite::future::block_on(assets::session_load::load_prepared_match_with_atlas(
            Ok(found.path),
            common_mp,
            asset_transport::LoadProgress::default(),
            frame::AssetFamilies::from_inventory(
                &content_inventory(&NamespaceTrees::discover(&games)),
                &frame::UiMenuDvars::default(),
            )
            .unwrap_or_else(|error| fatal(&error)),
            atlas,
            None,
        )) {
            assets::MatchLoadOutcome::Ready(prepared) => *prepared,
            assets::MatchLoadOutcome::Canceled => fatal("export-gltf: map walk canceled"),
            assets::MatchLoadOutcome::Refused(reason) => {
                fatal(&format!("export-gltf: map walk refused: {reason}"))
            }
        };
    if let Some(directory) = std::env::var_os("IW4L_FILM_MATERIALS") {
        assets::export_film_materials(&prepared, std::path::Path::new(&directory))
            .unwrap_or_else(|error| fatal(&format!("export-gltf materials: {error}")));
    }
    let summary = if let Some(scene) = merged {
        assets::export_prepared_scene_gltf(&artifacts, &scene.name, &prepared)
    } else {
        assets::export_prepared_world_gltf(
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

fn mw2_not_found(games: &asset_transport::GamesRoot, steam: &desktop::SteamProbe) -> String {
    use desktop::SteamCandidate;
    let instructions = if cfg!(windows) {
        "MW2 Multiplayer was not found.\n\n\
        Put a shortcut to the game folder next to iw4l.exe:\n\
        1. In Steam, right-click Call of Duty: Modern Warfare 2 > Manage > Browse local \
        files and copy the folder path from the address bar.\n\
        2. In the folder with iw4l.exe, right-click > New > Shortcut, paste the path and \
        name the shortcut Modern Warfare 2.\n\
        3. Launch iw4l.exe again.\n\nSearched:\n"
    } else {
        "MW2 Multiplayer was not found.\n\nCreate an iw4 symlink to the game's installation directory in the configured games root, then launch again.\n\nSearched:\n"
    };
    let mut text = instructions.to_owned();
    for folder in asset_transport::search_roots(&games.0) {
        text.push_str(&format!("  {}\n", folder.display()));
    }
    if games
        .0
        .join(desktop::MW2_SHORTCUT)
        .symlink_metadata()
        .is_ok()
    {
        text.push_str(&format!(
            "{} already exists, so Steam was not searched.\n",
            desktop::MW2_SHORTCUT
        ));
    } else if !steam.steam_found {
        text.push_str("Steam was not found on this PC.\n");
    } else {
        text.push_str("Tried in Steam:\n");
        for (_, folder, candidate) in steam
            .tried
            .iter()
            .filter(|(game, _, _)| *game == asset_core::FamilyId::IW4)
        {
            let outcome = match candidate {
                SteamCandidate::Missing => "not installed here".to_owned(),
                SteamCandidate::NoMultiplayerData => {
                    "multiplayer data is missing; verify the game files in Steam".to_owned()
                }
                SteamCandidate::Linked => "linked, but the game data could not be read".to_owned(),
                SteamCandidate::OneOfSeveral => {
                    "one of several installs; put a shortcut to the one to use".to_owned()
                }
                SteamCandidate::ShortcutFailed(error) => {
                    format!("found, but the shortcut was not created: {error}")
                }
            };
            text.push_str(&format!("  {}: {outcome}\n", folder.display()));
        }
    }
    text
}

fn run_menu(
    games: asset_transport::GamesRoot,
    artifacts: PathBuf,
    cheats: sim::HostCheats,
    steam: &desktop::SteamProbe,
) {
    start_perf(None, "menu");
    let ui_games = asset_game::ui_games_root(&games).unwrap_or_else(|error| {
        for line in asset_transport::games_content_report(&games) {
            diag::warn!(Launch, "{line}");
        }
        diag::warn!(Launch, "{error}");
        fatal(&mw2_not_found(&games, steam))
    });
    let shell_common = assets::spawn_load(assets::load_shell_common(games.clone()));
    let (mut menus, menu_report) = load_ui_menu_catalog(&ui_games);
    ui::install_frontend_menus(&mut menus).unwrap_or_else(|error| fatal(&error));
    for line in &menu_report {
        diag::info!(Launch, "{line}");
    }
    let missing = ["main", "main_text"]
        .into_iter()
        .filter(|name| menus.get(name).is_none())
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        fatal(&format!(
            "Cannot start the IW4 menu: {} not loaded from {}.\n\n\
             A missing menu can mean an absent file or a FastFile decoding failure. \
             Include the catalog details below when reporting this error.\n\n{}",
            missing.join(", "),
            ui_games.0.display(),
            menu_report.join("\n")
        ));
    }
    let maps = list_mp_map_packs(&games);
    diag::info!(
        Launch,
        "menu: {} maps in {} packs under {}",
        maps.iter().map(|pack| pack.maps.len()).sum::<usize>(),
        maps.len(),
        games.0.display()
    );
    let config = LaunchConfig {
        role: Role::Listen,
        zone: String::new(),
        games_root: games.0.clone(),
        artifacts,
    };
    let mut state = EngineState::new();
    if std::env::var_os("IW4L_PRESENT_MODE").is_some() {
        state.ui.present_mode_override = Some(ui::PresentModeOverride(launch_present_mode(false)));
    }
    let namespace_trees = NamespaceTrees::discover(&games);
    let have = content_inventory(&namespace_trees);
    let master_intent = if !have.contains_family("iw4") {
        diag::warn!(
            Net,
            "master browser disabled: IW4 common_mp.ff is not installed"
        );
        net::MasterLaunchIntent::disabled()
    } else {
        net::MasterLaunchIntent::browser_from_env(have).unwrap_or_else(|error| {
            diag::warn!(Net, "master browser disabled: {error}");
            net::MasterLaunchIntent::disabled()
        })
    };
    state.net.master_launch_intent = master_intent;
    crate::engine_state::init_default_runtime(
        &mut state,
        WindowPlugin {
            primary_window: Some(Window {
                title: "iw4l".into(),
                resolution: (1280, 720).into(),
                ..Default::default()
            }),
        },
    );
    state.shell_common_task = Some(ShellCommonTask {
        task: shell_common,
        perk_table: menus.string_table("mp/perkTable.csv").cloned(),
        started: std::time::Instant::now(),
    });
    state.frame.frontend_content_loading = true;
    register_shell_common_systems(&mut state);
    let strings = match load_localized_strings_for_zone(&ui_games, "iw4:code_post_gfx_mp") {
        Ok(loc) => {
            diag::info!(Launch, "menu: {} localize keys", loc.len());
            loc
        }
        Err(error) => {
            diag::warn!(Launch, "menu: localize: {error}");
            Default::default()
        }
    };
    state.session.frontend_content = Some(assets::FrontendContent { menus, strings });
    let menu_bank = match load_mp_sound_bank(&ui_games, "iw4:code_post_gfx_mp") {
        Ok(loaded) => {
            diag::info!(Launch, "menu: sound bank ready");
            for line in loaded.gap_lines() {
                diag::warn!(Launch, "menu: {line}");
            }
            let bank = std::sync::Arc::new(loaded.catalog);
            Some(bank)
        }
        Err(error) => {
            diag::warn!(Launch, "menu: sound bank: {error}");
            None
        }
    };

    let (menu_iwd, lines) = NamespaceSoundIwd::open(&namespace_trees);
    for line in lines {
        diag::info!(Launch, "menu: {line}");
    }
    let menu_iwd = std::sync::Arc::new(menu_iwd);
    if let Some(bank) = menu_bank {
        let clips = audio::ClipStore::start(std::sync::Arc::clone(&bank), Some(menu_iwd));
        state.audio.frontend_audio = Some(audio::FrontendAudio { bank, clips });
    }
    state.frame.launch_identity = Some(frame::Tracked::new(launch_identity(&config)));
    state.session.host_cheats = cheats;
    state.ui.menu_maps = MenuMapList(maps);
    state.frame.screen = AppScreen::MainMenu;
    state.ui.ui_asset_root = UiAssetRoot(Some(ui_games.0));
    state.session.startup_commands = StartupCommands {
        lines: console::startup_commands(),
    };
    state.scene.clear_color = ClearColor(Rgba::srgb(0.04, 0.045, 0.06));
    add_runtime_plugins(&mut state);
    if let Some(capture) = CaptureRequest::from_env() {
        queue_launch_capture(
            &mut state,
            CaptureRequest {
                exit_after_capture: true,
                any_screen: false,
                ..capture
            },
        );
    }
    run_manifest::announce_runtime(&mut state);
    if run_manifest::enabled() {
        run_manifest::insert(
            &mut state,
            "menu-session",
            None,
            "menu",
            &config.artifacts,
            asset_transport::LoadProgress::default(),
        );
    }
    let exit_code = crate::native_window::run(state);
    if run_manifest::enabled() {
        run_manifest::finish();
    }
    let _ = flush_perf();
    if exit_code != 0 {
        console::finish_exit(exit_code);
    }
}

fn run_play(
    games: asset_transport::GamesRoot,
    artifacts: PathBuf,
    name: String,
    zone_override: Option<String>,
    acceptance: Option<AcceptanceLaunch>,
) {
    if acceptance.is_some() {
        fatal("render acceptance requires `iw4l map <zone>` (not play)");
    }
    let playback = Playback::open(&artifacts, &name).unwrap_or_else(|e| {
        fatal(&format!("play: {e}"));
    });
    let zone = zone_override
        .or_else(|| playback.identity().zone_name().map(str::to_owned))
        .unwrap_or_else(|| {
            fatal(&format!(
                "play: recording {} has no zone — re-record on this build, or: make play {name} ZONE=<map>",
                playback.path().display()
            ));
        });
    diag::info!(Launch, "play: {} zone={zone}", playback.path().display());
    assets::MergedMap::install_recording_layout(&artifacts, playback.path(), &zone)
        .unwrap_or_else(|error| fatal(&format!("play layout: {error}")));
    let session = ReplayPlayback::new(playback);
    run_map(
        games,
        artifacts,
        zone,
        None,
        Role::Replay,
        Some(session),
        sim::HostCheats::default(),
    );
}

fn run_map(
    games: asset_transport::GamesRoot,
    artifacts: PathBuf,
    zone_arg: String,
    acceptance: Option<AcceptanceLaunch>,
    role: Role,
    playback: Option<ReplayPlayback>,
    cheats: sim::HostCheats,
) {
    let authority = matches!(role, Role::Listen | Role::Dedicated)
        && std::env::var("IW4L_MASTER_JOIN")
            .ok()
            .is_none_or(|value| value.trim().is_empty());
    let merged = if authority {
        assets::MergedMap::select(&artifacts, &zone_arg)
    } else {
        assets::MergedMap::find(&artifacts, &zone_arg)
    }
    .transpose()
    .unwrap_or_else(|error| fatal(&error));
    let zone_arg = merged
        .as_ref()
        .map_or(zone_arg, |merged| merged.zone().to_owned());
    let found = find_zone_file(&games, &zone_arg);
    let zone_arg_lc = zone_arg.trim().to_ascii_lowercase();
    let (parsed_game, requested_stem) = asset_transport::split_zone_key(&zone_arg_lc);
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
        Ok(path) => find_runtime_common_mp(&games, path).map(|z| z.path),
        Err(e) => Err(e.clone()),
    };
    let probe = launch_report(zone.clone(), common_mp.clone(), zone_ff.clone());
    let game = parsed_game.or_else(|| {
        found
            .as_ref()
            .ok()
            .and_then(|z| asset_transport::zone_game_for_path(&z.path))
    });
    let loading_worlds = merged
        .as_ref()
        .map(|merged| merged.loading_worlds(&games))
        .unwrap_or(Vec::new());
    let loading_title = merged.as_ref().map_or_else(
        || asset_transport::map_load_title(&zone_arg_lc, game),
        |merged| merged.name.clone(),
    );
    let namespace_trees = NamespaceTrees::discover(&games);
    let have = content_inventory(&namespace_trees);
    let families = if role == Role::Replay || std::env::var_os("IW4L_MASTER_JOIN").is_some() {
        frame::AssetFamilies(have.clone())
    } else {
        frame::AssetFamilies::from_inventory(&have, &frame::UiMenuDvars::default())
            .unwrap_or_else(|error| fatal(&error))
    };
    families
        .require_map(&zone_arg_lc)
        .unwrap_or_else(|error| fatal(&error));
    if let Some(game) = game {
        families
            .require_map(&format!("{}:{zone}", game.as_str()))
            .unwrap_or_else(|error| fatal(&error));
    }
    for world in merged.iter().flat_map(|merged| &merged.scene().worlds) {
        families
            .require_map(world)
            .unwrap_or_else(|error| fatal(&error));
    }
    let master_map = merged
        .as_ref()
        .map(|merged| merged.recording_name().to_owned())
        .unwrap_or_else(|| {
            game.map_or_else(
                || zone.clone(),
                |game| match game {
                    asset_core::FamilyId::IW4 => zone.clone(),
                    _ => format!("{}:{zone}", game.as_str()),
                },
            )
        });
    let requires = families.0.clone();

    let master_intent = if role == Role::Replay {
        net::MasterLaunchIntent::disabled()
    } else if !have.contains_family("iw4") {
        diag::warn!(
            Net,
            "master launch disabled: IW4 common_mp.ff is not installed"
        );
        net::MasterLaunchIntent::disabled()
    } else {
        net::MasterLaunchIntent::from_env_for_map(&master_map, have, requires).unwrap_or_else(
            |error| {
                diag::warn!(Net, "master launch disabled: {error}");
                net::MasterLaunchIntent::disabled()
            },
        )
    };

    let config = LaunchConfig {
        role: if master_intent.is_join() {
            Role::Client
        } else {
            role
        },
        zone: zone.clone(),
        games_root: games.0.clone(),
        artifacts,
    };
    start_perf(Some(zone.clone()), role_name(config.role));
    let bare_zone = zone.rsplit_once(':').map_or(zone.as_str(), |(_, z)| z);
    if bare_zone.starts_with("mp_") || bare_zone == "random-door" {
        assets::prewarm_match_common(
            zone_ff.as_ref().ok().cloned(),
            common_mp.as_ref().ok().cloned(),
            families.clone(),
        );
    }
    let (mut menus, menu_report) = load_ui_menu_catalog(&games);
    ui::install_frontend_menus(&mut menus).unwrap_or_else(|error| fatal(&error));
    for line in &menu_report {
        diag::info!(Launch, "{line}");
    }
    let progress = LoadProgress::default();
    let acceptance_run = acceptance
        .map(|a| AcceptanceRun {
            artifact_dir: a.dir,
            map: zone.clone(),
        })
        .or_else(|| AcceptanceRun::from_env(zone.clone()));
    let present_mode = launch_present_mode(acceptance_run.is_some());
    let mut state = EngineState::new();
    if acceptance_run.is_some() || std::env::var_os("IW4L_PRESENT_MODE").is_some() {
        state.ui.present_mode_override = Some(ui::PresentModeOverride(present_mode));
    }
    state.net.master_launch_intent = master_intent;
    let dedicated = config.role == Role::Dedicated;
    if dedicated {
        state.frame.headless = true;
    }
    crate::engine_state::init_default_runtime(
        &mut state,
        WindowPlugin {
            primary_window: (!dedicated).then(|| Window {
                title: match config.role {
                    Role::Replay => format!("iw4l — play {}", config.zone),
                    Role::Listen | Role::Dedicated => format!("iw4l — {}", config.zone),
                    Role::Client => format!("iw4l — join {}", config.zone),
                },
                resolution: (ACCEPTANCE_WIDTH, ACCEPTANCE_HEIGHT).into(),
                present_mode,
                ..Default::default()
            }),
        },
    );
    if let Ok(path) = &zone_ff {
        state.ui.loading_preview_source = Some(LoadingPreviewSource {
            path: path.clone(),
            map_name: zone.clone(),
            more: loading_worlds
                .iter()
                .skip(1)
                .filter_map(|world| Some((world.zone_ff.clone()?, world.zone.clone())))
                .collect(),
        });
    }
    let ui_games_root = asset_game::ui_games_root(&games).ok().map(|root| root.0);
    state.frame.launch_identity = Some(frame::Tracked::new(launch_identity(&config)));
    state.session.host_cheats = cheats;
    state.frame.launch_report.set(probe);
    state.session.frontend_content = Some(assets::FrontendContent {
        menus,
        ..Default::default()
    });
    state.session.load_runtime = assets::LoadRuntime::with_request(MatchLoadRequest {
        match_key: Default::default(),
        profile: None,
        zone: zone.clone(),
        zone_ff,
        common_mp,
        progress: progress.clone(),
        families: families,
        merged,
    });
    state.session.loading_screen = Some(
        LoadingScreen::new(
            progress.clone(),
            loading_title,
            sim::host_game_mode_kind().display_name().to_owned(),
        )
        .with_worlds(
            loading_worlds
                .iter()
                .map(|world| world.title.clone())
                .collect(),
        ),
    );
    state.ui.ui_asset_root = UiAssetRoot(ui_games_root);
    state.session.startup_commands = StartupCommands {
        lines: console::startup_commands(),
    };
    state.scene.clear_color = ClearColor(Rgba::BLACK);
    state.frame.screen = AppScreen::Loading;
    if let Some(run) = acceptance_run {
        diag::info!(
            Launch,
            "render acceptance: dir={} map={} {}x{} {:?}",
            run.artifact_dir.display(),
            run.map,
            ACCEPTANCE_WIDTH,
            ACCEPTANCE_HEIGHT,
            present_mode
        );

        state.frame.ui_draw = UiDraw(false);
        state.render.acceptance_run = Some(run);
    }
    match config.role {
        Role::Replay => add_runtime_plugins_with_role(&mut state, frame::RuntimeRole::Replay),
        Role::Listen | Role::Dedicated => add_runtime_plugins(&mut state),
        Role::Client => add_runtime_plugins_with_role(&mut state, frame::RuntimeRole::Client),
    }
    if !dedicated {
        register_shell_common_systems(&mut state);
    }
    state.session.scope_control.begin_load();
    // The demo, before the playback moves into the state: it names the workload
    // in the bench manifest, and "same demo" is what makes two runs comparable
    // at all. The whole path, not a stem — a clip is `clips/<id>/clip.iw4ldemo`,
    // whose stem is `clip` for every clip ever recorded.
    let demo = playback
        .as_ref()
        .map(|playback| playback.path().display().to_string());
    if let Some(playback) = playback {
        state.replay.playback = Some(playback);
    }
    if let Some(capture) = CaptureRequest::from_env() {
        queue_launch_capture(&mut state, capture);
    }
    run_manifest::announce_runtime(&mut state);
    let bench = run_manifest::enabled();
    if bench {
        run_manifest::insert(
            &mut state,
            &zone,
            demo.as_deref(),
            role_name(config.role),
            &config.artifacts,
            progress.clone(),
        );
    }
    let exit_code = crate::native_window::run(state);
    if bench {
        run_manifest::finish();
    }
    let _ = flush_perf();
    if exit_code != 0 {
        console::finish_exit(exit_code);
    }
}

pub(crate) fn content_inventory(trees: &NamespaceTrees) -> master_protocol::ContentFamilies {
    net::content_inventory(trees.present().map(|(id, _)| id.as_str()))
}

fn start_perf(zone: Option<String>, role: &str) {
    if let Err(error) = perf::start(perf::RunMetadata {
        zone,
        role: role.to_owned(),
        focus: std::env::var("IW4L_PERF_FOCUS").ok(),
    }) {
        diag::error!(Launch, "perf: start failed: {error}");
    }
}

fn flush_perf() -> Option<PathBuf> {
    match perf::flush() {
        Ok(path) => path,
        Err(error) => {
            diag::error!(Launch, "perf: flush failed: {error}");
            None
        }
    }
}

fn queue_launch_capture(state: &mut EngineState, request: CaptureRequest) {
    state.render.capture_queue.push(request);
}

const fn role_name(role: Role) -> &'static str {
    match role {
        Role::Listen => "listen",
        Role::Dedicated => "dedicated",
        Role::Client => "client",
        Role::Replay => "replay",
    }
}

fn launch_present_mode(acceptance: bool) -> PresentMode {
    if acceptance {
        return ACCEPTANCE_PRESENT_MODE;
    }
    match std::env::var("IW4L_PRESENT_MODE").ok().as_deref() {
        Some("AutoNoVsync") => PresentMode::AutoNoVsync,
        Some("Immediate") => PresentMode::Immediate,
        Some("Mailbox") => PresentMode::Mailbox,
        Some("Fifo") => PresentMode::Fifo,
        Some(other) => {
            diag::warn!(Launch, "unknown IW4L_PRESENT_MODE={other}; using Fifo");
            PresentMode::default()
        }
        None => PresentMode::default(),
    }
}
