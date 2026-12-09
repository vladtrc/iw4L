use crate::native_controls::{Control, directional, hit};
use frame::FrameState;
use frame::input::{KeyCode, MouseButton};
use frame::pose::LocalPose;
use frame::{AppScreen, RuntimeRole};
use std::path::PathBuf;
use std::sync::Arc;
use ui::native_ui::{
    NativeUi, NativeUiFont,
    canvas::{Canvas, text_width},
};

use async_task::Task;
use futures_lite::future;
use glam::prelude::*;
use render_frontend::scene::{ActiveSceneCamera, CameraView, RenderSceneState};
use replay::{Playback, PlaybackControl, ReplayState};
use tracing::warn;

use crate::project::{CameraKey, CameraMode, FilmInfo, Project, Segment, inspect};
use crate::state::TheaterState;

#[derive(Clone, Debug)]
pub(crate) enum EditorAction {
    Open(PathBuf),
    Pause,
    Rate(f32),
    Step,
    Seek(u64),
    Skip(i64),
    Event(bool),
    Perspective,
    CameraMode(CameraMode),
    Player(bool),
    Hud,
    Controls,
    Tools,
    Record,
    Screenshot,
    Bookmark,
    CameraKey,
    Dolly,
    Attach(i32),
    Highlights,
    Save,
    Load,
    Export(String, usize),
    Delete(usize),
    Trim(usize, bool),
    Fov(f32),
    AttachNext,
    DeleteCamera,
    EditCamera(u64),
    UpdateCamera(u64),
    RetimeCamera(u64),
    RemoveCamera(u64),
    CameraPage(bool),
    CutPage(bool),
    Move(usize, usize),
    Preview,
    Exit,
}

struct CleanCapture {
    paths: Vec<PathBuf>,
    controls: bool,
    hud: bool,
    frames_left: u8,
    queued: bool,
}

pub(crate) struct EditorState {
    pub actions: Vec<EditorAction>,
    active: bool,
    closing: bool,
    path: Option<PathBuf>,
    info: FilmInfo,
    task: Option<Task<Result<FilmInfo, String>>>,
    seek_task: Option<Task<Result<(Playback, PlaybackControl), String>>>,
    export_task: Option<Task<Result<String, String>>>,
    project: Project,
    capture_start: Option<u64>,
    cut_page: usize,
    camera_page: usize,
    show_controls: bool,
    show_tools: bool,
    show_hud: bool,
    free: Option<LocalPose>,
    fov: f32,
    status: String,
    seek_loading: bool,
    seek_fade: f32,
    preview_segment: Option<usize>,
    screenshot_hold: f32,
    screenshot_taken: bool,
    capture: Option<CleanCapture>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            actions: Vec::new(),
            active: false,
            closing: false,
            path: None,
            info: FilmInfo::default(),
            task: None,
            seek_task: None,
            export_task: None,
            project: Project::default(),
            capture_start: None,
            cut_page: 0,
            camera_page: 0,
            show_controls: true,
            show_tools: false,
            show_hud: true,
            free: None,
            fov: 80.0,
            status: String::new(),
            seek_loading: false,
            seek_fade: 0.0,
            preview_segment: None,
            screenshot_hold: 0.0,
            screenshot_taken: false,
            capture: None,
        }
    }
}

pub fn pre_update_attach_editor(theater: &mut TheaterState, replay: &mut ReplayState) {
    attach_editor(&mut theater.editor, replay);
}

pub fn update_select_player(
    theater: &TheaterState,
    frame: &mut FrameState,
    net: &mut net::NetState,
    scene: &mut RenderSceneState,
    replay: &ReplayState,
) {
    select_player(&theater.editor, frame, net, scene, replay);
}

pub fn update_camera_step(
    theater: &mut TheaterState,
    frame: &FrameState,
    net: &mut net::NetState,
    scene: &mut RenderSceneState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    replay: &ReplayState,
    console: &console::ConsoleDomain,
) {
    if frame.in_match() && replay.playback.is_some() {
        update_camera(
            &mut theater.editor,
            frame,
            net,
            scene,
            anim,
            replay,
            console,
        );
    }
}

pub fn update_ui(
    theater: &mut TheaterState,
    frame: &mut FrameState,
    scene: &RenderSceneState,
    replay: &ReplayState,
    ui: &mut ui::UiState,
    console: &console::ConsoleDomain,
) {
    crate::navigation::navigate(
        frame,
        console.state.open,
        &mut theater.browser,
        &mut theater.editor,
        &mut theater.view,
        &mut theater.navigation,
    );
    crate::browser::run_browser_actions_and_scan(frame, &mut theater.browser, &mut theater.editor);
    draw_editor(&theater.editor, frame, replay, ui, &mut theater.view);
    crate::browser::run_draw_browser(frame, scene, ui, &mut theater.browser);
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit domain state references replace World lookup."
)]
pub fn update_diag(
    theater: &mut TheaterState,
    frame: &mut FrameState,
    net: &net::NetState,
    scene: &RenderSceneState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    session: &mut session::SessionState,
    replay: &mut ReplayState,
    ui: &mut ui::UiState,
    console: &console::ConsoleDomain,
) {
    route_commands(theater, frame, console);
    hotkeys(&mut theater.editor, frame, console);
    apply_actions(theater, frame, net, scene, anim, session, replay);
    seek_cover(&mut theater.editor, frame, replay, ui);
}

pub(crate) fn release_editor(
    theater: &mut TheaterState,
    frame: &mut FrameState,
    scene: &mut RenderSceneState,
    replay: &mut ReplayState,
) {
    if !theater.editor.active && !theater.editor.closing {
        return;
    }
    theater.editor = EditorState::default();
    replay.pending_arm = replay::PendingReplayArm::default();
    theater.browser.open = false;
    theater.browser.actions.clear();
    frame.ui_overlay_input.0 = false;
    frame.ui_pointer_free.0 = false;
    frame.hud_draw.0 = true;
    scene.sim_camera.view_override = None;
    frame.ui_menu_request.push(frame::UiMenuRequest::Close(
        "iw4l_theater_background".into(),
    ));
    frame
        .ui_menu_request
        .push(frame::UiMenuRequest::Open("iw4l_main".into()));
}

fn attach_editor(state: &mut EditorState, replay: &mut ReplayState) {
    if state.closing {
        return;
    }
    if replay.pending_arm.playback.is_some() {
        return;
    }
    let Some(playback) = replay.playback.as_mut() else {
        return;
    };
    if state.seek_loading {
        state.status = "Ready".into();
    }
    state.seek_loading = false;
    if playback.quit_on_end && !state.active {
        return;
    }
    state.active = true;
    playback.retain_at_end = true;
    if state.path.as_deref() != Some(playback.path()) {
        let path = playback.path().to_path_buf();
        *state = EditorState {
            active: true,
            path: Some(path.clone()),
            ..Default::default()
        };
        state.task = Some(assets::spawn_load(async move { inspect(&path) }));
    }
    if let Some(task) = state.task.as_mut()
        && let Some(result) = future::block_on(future::poll_once(task))
    {
        state.task = None;
        match result {
            Ok(info) => {
                state.project.source_frames = info.frames;
                state.project.source_sha256 = info.source_sha256.clone();
                state.project.player = info
                    .killcam_viewer
                    .or_else(|| info.players.first().copied())
                    .unwrap_or(0);
                state.info = info;
                state.status = "Space pause · F3 camera · F4 controls · F2 HUD".into();
            }
            Err(error) => {
                warn!("theater recording index failed: {error}");
                state.status = error;
            }
        }
    }
}

pub fn register_command(console: &mut console::ConsoleDomain) {
    console.registry.register(
        console::CommandSpec::new("ui_theater").usage("ui_theater — open the saved film library"),
    );
    console.registry.register(console::CommandSpec::new("theater").usage("theater [pause|speed N|step|seek SECONDS|camera|player|record|shot|bookmark|key|dolly|attach ENTITY|highlights|save|load|export NAME [SEGMENT]|delete SEGMENT|move FROM TO|preview|exit]"));
}

fn route_commands(
    theater: &mut TheaterState,
    frame: &mut FrameState,
    console: &console::ConsoleDomain,
) {
    let identity = frame.launch_identity.as_ref().map(|id| id.get());
    for command in console.command_journal.read(&mut theater.command_cursor) {
        if command.name == "ui_theater"
            || (command.name == "theater"
                && command.args.is_empty()
                && frame.screen == AppScreen::MainMenu)
        {
            if frame.screen != AppScreen::MainMenu {
                continue;
            }
            theater.browser.show();
            frame
                .ui_menu_request
                .push(frame::UiMenuRequest::Close("iw4l_main".into()));
            continue;
        }
        if command.name != "theater" {
            continue;
        }
        let args: Vec<_> = command.args.iter().map(String::as_str).collect();
        let action = match args.as_slice() {
            [] | ["pause"] => Some(EditorAction::Pause),
            ["play", name] => identity.map(|identity| {
                EditorAction::Open(replay::resolve_playback_path(&identity.artifacts, name))
            }),
            ["speed", value] => value
                .parse::<f32>()
                .ok()
                .filter(|v| v.is_finite() && (0.05..=16.0).contains(v))
                .map(EditorAction::Rate),
            ["step"] => Some(EditorAction::Step),
            ["seek", value] => value
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
                .map(|v| EditorAction::Seek((v * 1000.0 / net::AUTHORITY_MS as f64) as u64)),
            ["camera"] => Some(EditorAction::Perspective),
            ["player"] => Some(EditorAction::Player(true)),
            ["record"] => Some(EditorAction::Record),
            ["shot"] => Some(EditorAction::Screenshot),
            ["bookmark"] => Some(EditorAction::Bookmark),
            ["key"] => Some(EditorAction::CameraKey),
            ["dolly"] => Some(EditorAction::Dolly),
            ["attach", value] => value.parse().ok().map(EditorAction::Attach),
            ["hud"] => Some(EditorAction::Hud),
            ["controls"] => Some(EditorAction::Controls),
            ["highlights"] => Some(EditorAction::Highlights),
            ["save"] => Some(EditorAction::Save),
            ["load"] => Some(EditorAction::Load),
            ["export", name] => Some(EditorAction::Export((*name).into(), 0)),
            ["export", name, index] => index
                .parse()
                .ok()
                .map(|i| EditorAction::Export((*name).into(), i)),
            ["delete", index] => index.parse().ok().map(EditorAction::Delete),
            ["move", from, to] => from
                .parse()
                .ok()
                .zip(to.parse().ok())
                .map(|(f, t)| EditorAction::Move(f, t)),
            ["preview"] => Some(EditorAction::Preview),
            ["exit"] => Some(EditorAction::Exit),
            _ => None,
        };
        match action {
            Some(action) => theater.editor.actions.push(action),
            None => theater.editor.status = "Invalid theater command. Use help theater.".into(),
        }
    }
}

fn hotkeys(state: &mut EditorState, frame: &FrameState, console: &console::ConsoleDomain) {
    if !state.active || console.state.open || frame.screen != AppScreen::InGame {
        return;
    }
    let input = &frame.input_frame;
    for (key, action) in [
        (KeyCode::Space, EditorAction::Pause),
        (KeyCode::F2, EditorAction::Hud),
        (KeyCode::F3, EditorAction::Perspective),
        (KeyCode::F4, EditorAction::Controls),
        (KeyCode::ArrowLeft, EditorAction::Skip(-100)),
        (KeyCode::ArrowRight, EditorAction::Skip(100)),
        (KeyCode::ArrowDown, EditorAction::Rate(0.5)),
        (KeyCode::ArrowUp, EditorAction::Rate(2.0)),
        (KeyCode::Period, EditorAction::Step),
        (KeyCode::Comma, EditorAction::Skip(-1)),
        (KeyCode::Home, EditorAction::Seek(0)),
        (KeyCode::KeyB, EditorAction::Bookmark),
        (KeyCode::PageUp, EditorAction::Player(false)),
        (KeyCode::PageDown, EditorAction::Player(true)),
        (KeyCode::KeyK, EditorAction::CameraKey),
    ] {
        if input.keys.just_pressed(key) {
            state.actions.push(action);
        }
    }
    if !state.show_controls && state.project.camera_mode != CameraMode::Free {
        if input.mouse.just_pressed(MouseButton::Left) {
            state.actions.push(EditorAction::Player(false));
        }
        if input.mouse.just_pressed(MouseButton::Right) {
            state.actions.push(EditorAction::Player(true));
        }
    }
    if input.keys.just_pressed(KeyCode::KeyR) {
        state.screenshot_hold = 0.0;
        state.screenshot_taken = false;
    }
    if input.keys.pressed(KeyCode::KeyR) {
        state.screenshot_hold += frame.time.delta_secs();
        if state.screenshot_hold >= 0.5 && !state.screenshot_taken {
            state.actions.push(EditorAction::Screenshot);
            state.screenshot_taken = true;
        }
    }
    if input.keys.just_released(KeyCode::KeyR) && !state.screenshot_taken {
        state.actions.push(EditorAction::Record);
    }
}

fn seek(state: &mut EditorState, frame: u64, control: PlaybackControl) -> Result<(), String> {
    if state.info.frames == 0 {
        return Err("recording index is still loading".into());
    }
    let path = state.path.as_ref().ok_or("no recording")?.clone();
    let target = frame.min(state.info.frames.saturating_sub(1));
    let index = state.info.seek.clone();
    state.seek_task = Some(assets::spawn_load(async move {
        let mut playback = Playback::open_path(&path).map_err(|e| e.to_string())?;
        playback.seek(target, &index).map_err(|e| e.to_string())?;
        Ok((playback, control))
    }));
    state.preview_segment = None;
    state.status = "Seeking…".into();
    Ok(())
}

fn apply_actions(
    theater: &mut TheaterState,
    frame: &FrameState,
    net: &net::NetState,
    scene: &RenderSceneState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    session: &mut session::SessionState,
    replay: &mut ReplayState,
) {
    let state = &mut theater.editor;
    let browser = &mut theater.browser;
    let playback = &mut replay.playback;
    let pending = &mut replay.pending_arm;
    let swap = &mut session.session_swap_request;
    let identity = frame.launch_identity.as_ref().map(|id| id.get());
    let camera = Some(&scene.active_camera);
    let presented = Some(&net.presented);
    let view = Some(&anim.session_view_kick);

    let actions = std::mem::take(&mut state.actions);
    for action in actions {
        if let EditorAction::Open(path) = action {
            let result = Playback::open_path(&path)
                .map_err(|e| e.to_string())
                .and_then(|film| {
                    let zone = film
                        .identity()
                        .zone_name()
                        .ok_or("recording has no map identity")?
                        .to_owned();
                    swap.request_demo(path.to_string_lossy().into_owned(), zone, false)?;
                    state.seek_task = None;
                    state.seek_loading = false;
                    state.preview_segment = None;
                    pending.control = None;
                    pending.playback = Some(film);
                    pending.quit_on_end = false;
                    pending.in_place = false;
                    browser.open = false;
                    state.active = true;
                    state.closing = false;
                    state.path = None;
                    Ok(())
                });
            if let Err(error) = result {
                state.status = error;
            }
            continue;
        }
        if state.closing {
            continue;
        }
        let Some(playback) = playback.as_mut() else {
            state.status = "Open a saved recording from Theater first.".into();
            continue;
        };
        state.active = true;
        playback.quit_on_end = false;
        playback.retain_at_end = true;
        if matches!(
            action,
            EditorAction::Pause
                | EditorAction::Rate(_)
                | EditorAction::Step
                | EditorAction::Seek(_)
                | EditorAction::Skip(_)
                | EditorAction::Event(_)
                | EditorAction::EditCamera(_)
        ) {
            state.preview_segment = None;
            playback.control.stop_at = None;
        }
        let frame = playback.ticks().saturating_sub(1);
        let result: Result<(), String> = (|| {
            match action {
                EditorAction::Pause => {
                    if playback.ended {
                        seek(state, 0, PlaybackControl::default())?;
                    } else {
                        playback.control.paused = !playback.control.paused;
                    }
                }
                EditorAction::Rate(rate) => {
                    playback.control.rate = rate;
                    playback.control.paused = false;
                }
                EditorAction::Step => playback.step(),
                EditorAction::Seek(target) => {
                    let control = playback.control;
                    seek(state, target, control)?;
                }
                EditorAction::Skip(delta) => {
                    let target = frame.saturating_add_signed(delta);
                    let mut control = playback.control;
                    control.steps = 0;
                    control.paused = true;
                    seek(state, target, control)?;
                }
                EditorAction::Event(next) => {
                    let target = if next {
                        state.info.events.iter().find(|e| e.frame > frame)
                    } else {
                        state.info.events.iter().rev().find(|e| e.frame < frame)
                    }
                    .map(|e| e.frame)
                    .ok_or("no more events")?;
                    seek(state, target, playback.control)?;
                }
                EditorAction::CameraMode(mode) => {
                    state.fov =
                        view.map_or(state.fov, |view| view.horiz_fov_deg.clamp(10.0, 150.0));
                    state.project.camera_mode = mode;
                    state.free = camera.and_then(ActiveSceneCamera::host_pose);
                }
                EditorAction::Perspective => {
                    state.fov =
                        view.map_or(state.fov, |view| view.horiz_fov_deg.clamp(10.0, 150.0));
                    state.project.camera_mode = state.project.camera_mode.next();
                    state.free = camera.and_then(ActiveSceneCamera::host_pose);
                }
                EditorAction::Player(next) => {
                    let players = &state.info.players;
                    if !players.is_empty() {
                        let current = players
                            .iter()
                            .position(|&p| p == state.project.player)
                            .unwrap_or(0);
                        let index = if next {
                            (current + 1) % players.len()
                        } else {
                            (current + players.len() - 1) % players.len()
                        };
                        state.project.player = players[index];
                    }
                }
                EditorAction::Hud => state.show_hud = !state.show_hud,
                EditorAction::Controls => state.show_controls = !state.show_controls,
                EditorAction::Record => {
                    if let Some(start) = state.capture_start.take() {
                        let end = playback.ticks().min(state.info.frames);
                        if end <= start {
                            return Err("segment end must follow its start".into());
                        }
                        state.project.segments.push(Segment { start, end });
                    } else {
                        state.capture_start = Some(frame);
                    }
                }
                EditorAction::Screenshot => {
                    let preview = state
                        .path
                        .as_ref()
                        .ok_or("no recording")?
                        .with_extension("png");
                    let identity = identity.as_ref().ok_or("recording directory unavailable")?;
                    let id = replay::new_ulid().map_err(|e| e.to_string())?;
                    let screenshot = identity
                        .artifacts
                        .join("screenshots")
                        .join(format!("theater-{id}.png"));
                    arm_capture(state, vec![preview, screenshot])?;
                    state.status = "Clean screenshot queued.".into();
                }
                EditorAction::Bookmark => {
                    if !state.project.bookmarks.contains(&frame) {
                        state.project.bookmarks.push(frame);
                        state.project.bookmarks.sort_unstable();
                    }
                }
                EditorAction::CameraKey => {
                    let cam = camera
                        .and_then(ActiveSceneCamera::get)
                        .ok_or("camera unavailable")?;
                    let (transform, world) = (&cam.host_pose, &cam.world);
                    let fov = view.map_or(state.fov, |view| view.horiz_fov_deg.clamp(10.0, 150.0));
                    state.project.add_camera(CameraKey {
                        frame,
                        origin: transform.translation.to_array(),
                        rotation: transform.rotation.to_array(),
                        fov,
                        world: Some(world.0),
                    });
                }
                EditorAction::Dolly => {
                    if state.project.cameras.is_empty() {
                        return Err("place camera keys first (K)".into());
                    }
                    state.project.camera_mode = CameraMode::Dolly;
                }
                EditorAction::Attach(entnum) => {
                    state.project.attached_entity = Some(entnum);
                    state.project.camera_mode = CameraMode::Attached;
                    state.free = camera.and_then(ActiveSceneCamera::host_pose);
                }
                EditorAction::Highlights => {
                    let events = state.info.events.clone();
                    let player = state.project.player;
                    let frames = state.info.frames;
                    state.project.highlights(&events, player, frames);
                }
                EditorAction::Save => {
                    state
                        .project
                        .validate(state.info.frames, &state.info.source_sha256)?;
                    let bytes =
                        serde_json::to_vec_pretty(&state.project).map_err(|e| e.to_string())?;
                    let path = state
                        .path
                        .as_ref()
                        .ok_or("no recording")?
                        .with_extension("theater.json");
                    let temporary = path.with_extension("json.part");
                    std::fs::write(&temporary, bytes).map_err(|e| e.to_string())?;
                    std::fs::rename(temporary, path).map_err(|e| e.to_string())?;
                    state.status = "Project saved.".into();
                }
                EditorAction::Load => {
                    let bytes = std::fs::read(
                        state
                            .path
                            .as_ref()
                            .ok_or("no recording")?
                            .with_extension("theater.json"),
                    )
                    .map_err(|e| e.to_string())?;
                    let project: Project =
                        serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                    project.validate(state.info.frames, &state.info.source_sha256)?;
                    if !state.info.players.is_empty()
                        && !state.info.players.contains(&project.player)
                    {
                        return Err("project selects a player absent from this recording".into());
                    }
                    state.project = project;
                }
                EditorAction::Export(name, index) => {
                    if state.export_task.is_some() {
                        return Err("an export is already running".into());
                    }
                    let name = replay::sanitize_demo_name(&name).ok_or("export name is empty")?;
                    let identity = identity.as_ref().ok_or("recording directory unavailable")?;
                    let destination = replay::demo_path(&identity.artifacts, &name);
                    let segment = *state
                        .project
                        .segments
                        .get(index)
                        .ok_or("segment index is out of range")?;
                    let project = Project {
                        source_frames: state.info.frames,
                        source_sha256: state.info.source_sha256.clone(),
                        segments: vec![segment],
                        ..Default::default()
                    };
                    let source = state.path.clone().ok_or("no recording")?;
                    state.export_task = Some(assets::spawn_load(async move {
                        let count = crate::project::export(&source, &destination, &project)?;
                        Ok(format!("Exported {count} frames to {name}."))
                    }));
                    state.status = "Exporting demo…".into();
                }
                EditorAction::Trim(index, start) => {
                    let total = state.info.frames;
                    let segment = state
                        .project
                        .segments
                        .get_mut(index)
                        .ok_or("segment index is out of range")?;
                    if start {
                        if frame >= segment.end {
                            return Err("start must precede end".into());
                        }
                        segment.start = frame;
                    } else {
                        let end = (frame + 1).min(total);
                        if end <= segment.start {
                            return Err("end must follow start".into());
                        }
                        segment.end = end;
                    }
                }
                EditorAction::Fov(delta) => {
                    if matches!(
                        state.project.camera_mode,
                        CameraMode::FirstPerson | CameraMode::Dolly
                    ) {
                        return Err(
                            "Edit FOV in Free camera; Dolly uses saved waypoint FOVs.".into()
                        );
                    }
                    state.fov = (state.fov + delta).clamp(10.0, 150.0);
                }
                EditorAction::AttachNext => {
                    let snapshot = presented
                        .as_ref()
                        .and_then(|p| p.snapshot())
                        .ok_or("no recorded objects")?;
                    let targets: Vec<i32> = snapshot.projectiles.iter().map(|p| p.entnum).collect();
                    if targets.is_empty() {
                        return Err("no recorded projectiles in this frame".into());
                    }
                    let next = state
                        .project
                        .attached_entity
                        .and_then(|n| targets.iter().position(|&p| p == n))
                        .map_or(0, |i| (i + 1) % targets.len());
                    state.project.attached_entity = Some(targets[next]);
                    state.project.camera_mode = CameraMode::Attached;
                    state.free = camera.and_then(ActiveSceneCamera::host_pose);
                }
                EditorAction::DeleteCamera => state.project.cameras.retain(|c| c.frame != frame),
                EditorAction::EditCamera(key_frame) => {
                    let key = *state
                        .project
                        .cameras
                        .iter()
                        .find(|key| key.frame == key_frame)
                        .ok_or("waypoint no longer exists")?;
                    state.free = Some(
                        LocalPose::from_translation(Vec3::from_array(key.origin))
                            .with_rotation(Quat::from_array(key.rotation)),
                    );
                    state.fov = key.fov;
                    state.project.camera_mode = CameraMode::Free;
                    let control = PlaybackControl {
                        paused: true,
                        steps: 0,
                        ..playback.control
                    };
                    seek(state, key_frame, control)?;
                }
                EditorAction::UpdateCamera(key_frame) => {
                    let cam = camera
                        .and_then(ActiveSceneCamera::get)
                        .ok_or("camera unavailable")?;
                    let (pose, world) = (&cam.host_pose, &cam.world);
                    let fov = view.map_or(state.fov, |view| view.horiz_fov_deg.clamp(10.0, 150.0));
                    let key = state
                        .project
                        .cameras
                        .iter_mut()
                        .find(|key| key.frame == key_frame)
                        .ok_or("waypoint no longer exists")?;
                    key.world = Some(world.0);
                    key.origin = pose.translation.to_array();
                    key.rotation = pose.rotation.to_array();
                    key.fov = fov;
                }
                EditorAction::RetimeCamera(key_frame) => {
                    if state
                        .project
                        .cameras
                        .iter()
                        .any(|key| key.frame == frame && key.frame != key_frame)
                    {
                        return Err("another waypoint already uses this time".into());
                    }
                    let key = state
                        .project
                        .cameras
                        .iter_mut()
                        .find(|key| key.frame == key_frame)
                        .ok_or("waypoint no longer exists")?;
                    key.frame = frame;
                    state.project.cameras.sort_by_key(|key| key.frame);
                }
                EditorAction::RemoveCamera(key_frame) => {
                    state.project.cameras.retain(|key| key.frame != key_frame)
                }
                EditorAction::CameraPage(next) => {
                    let max = state.project.cameras.len().saturating_sub(1) / 3;
                    state.camera_page = if next {
                        (state.camera_page + 1).min(max)
                    } else {
                        state.camera_page.saturating_sub(1)
                    };
                }

                EditorAction::CutPage(next) => {
                    let max = state.project.segments.len().saturating_sub(1) / 3;
                    state.cut_page = if next {
                        (state.cut_page + 1).min(max)
                    } else {
                        state.cut_page.saturating_sub(1)
                    };
                }
                EditorAction::Delete(index) => {
                    if index >= state.project.segments.len() {
                        return Err("segment index is out of range".into());
                    }
                    state.project.segments.remove(index);
                }
                EditorAction::Move(from, to) => {
                    if from >= state.project.segments.len() || to >= state.project.segments.len() {
                        return Err("segment index is out of range".into());
                    }
                    let segment = state.project.segments.remove(from);
                    state.project.segments.insert(to, segment);
                }
                EditorAction::Preview => {
                    let segment = state
                        .project
                        .segments
                        .first()
                        .ok_or("record a segment first")?;
                    let start = segment.start;
                    let end = segment.end;
                    seek(
                        state,
                        start,
                        PlaybackControl {
                            stop_at: Some(end),
                            ..Default::default()
                        },
                    )?;
                    state.preview_segment = Some(0);
                }
                EditorAction::Tools => state.show_tools = !state.show_tools,
                EditorAction::Exit => {
                    swap.request_menu()?;
                    state.seek_task = None;
                    state.seek_loading = false;
                    state.preview_segment = None;
                    state.active = false;
                    state.closing = true;
                    state.task = None;
                    state.capture = None;
                    state.capture_start = None;
                    state.free = None;
                    pending.playback = None;
                    pending.control = None;
                    pending.in_place = false;
                    browser.open = false;
                }
                EditorAction::Open(_) => unreachable!(),
            }
            Ok(())
        })();
        if let Err(error) = result {
            warn!("theater command refused: {error}");
            state.status = error;
        }
    }
    state.cut_page = state
        .cut_page
        .min(state.project.segments.len().saturating_sub(1) / 3);
    state.camera_page = state
        .camera_page
        .min(state.project.cameras.len().saturating_sub(1) / 3);
    if let Some(task) = state.export_task.as_mut()
        && let Some(result) = future::block_on(future::poll_once(task))
    {
        state.export_task = None;
        state.status = result.unwrap_or_else(|error| error);
    }
    if let Some(task) = state.seek_task.as_mut()
        && let Some(result) = future::block_on(future::poll_once(task))
    {
        state.seek_task = None;
        let result = result.map(|(film, control)| {
            pending.control = Some(control);
            pending.playback = Some(film);
            pending.quit_on_end = false;
            pending.in_place = true;
            state.seek_loading = true;
        });
        if let Err(error) = result {
            state.status = error;
            state.preview_segment = None;
        }
    }
    if state.seek_task.is_some() {
        if let Some(playback) = playback.as_mut() {
            playback.control.paused = true;
        }
        return;
    }
    if state.seek_loading {
        return;
    }
    if let Some(playback) = playback.as_mut()
        && let Some(index) = state.preview_segment
        && let Some(segment) = state.project.segments.get(index)
        && playback.ticks() >= segment.end
    {
        if let Some(next) = state.project.segments.get(index + 1) {
            let start = next.start;
            let end = next.end;
            if let Err(error) = seek(
                state,
                start,
                PlaybackControl {
                    stop_at: Some(end),
                    ..Default::default()
                },
            ) {
                state.status = error;
                state.preview_segment = None;
            } else {
                state.preview_segment = Some(index + 1);
            }
        } else {
            playback.control.paused = true;
            state.preview_segment = None;
        }
    }
}

fn render_pov_override() -> Option<u32> {
    static POV: std::sync::OnceLock<Option<u32>> = std::sync::OnceLock::new();
    *POV.get_or_init(|| {
        std::env::var("IW4L_RENDER_POV")
            .ok()
            .and_then(|v| v.trim().parse::<u32>().ok())
    })
}

fn select_player(
    state: &EditorState,
    frame: &mut FrameState,
    net: &mut net::NetState,
    scene: &mut RenderSceneState,
    replay: &ReplayState,
) {
    if replay.playback.is_some() && frame.role == RuntimeRole::Replay {
        let player = if state.active {
            Some(state.project.player)
        } else {
            render_pov_override()
        };
        if let Some(player) = player {
            net.local_present_client.0 = sim::ClientId(player);
            if net.game_active.0 {
                frame.screen = AppScreen::InGame;
                scene.sim_camera.enabled = true;
                scene.sim_camera.freeze_fly = true;
            }
        }
    }
}

fn update_camera(
    state: &mut EditorState,
    frame: &FrameState,
    net: &mut net::NetState,
    scene: &mut RenderSceneState,
    anim: &render_frontend::presentation_anim::RenderAnimState,
    replay: &ReplayState,
    console: &console::ConsoleDomain,
) {
    let camera = &mut scene.sim_camera;
    let presented = &mut net.presented;
    let collision = &anim.dyn_ent_phys_clip;
    let clock = &net.frame_clock;
    let level = Some(&net.client_level);

    camera.view_override = None;
    presented.set_external_camera(false);
    let Some(playback) = replay.playback.as_ref() else {
        return;
    };
    if !state.active {
        return;
    }
    let mode = state.project.camera_mode;
    if mode == CameraMode::FirstPerson {
        if presented.snapshot().is_some_and(|snapshot| {
            snapshot
                .meta
                .for_client(sim::ClientId(state.project.player))
                .is_some_and(|meta| meta.killcam_hud.is_some())
        }) {
            return;
        }
        presented.set_first_person_camera();
        return;
    }
    let Some(current) = scene.active_camera.host_pose() else {
        return;
    };
    let transform = match mode {
        CameraMode::Free => {
            let mut transform = state.free.unwrap_or(current);
            if !console.state.open {
                if frame.input_frame.mouse.pressed(MouseButton::Right) {
                    transform.rotate_z(-frame.input_frame.motion.x * 0.003);
                    transform.rotate_local_x(-frame.input_frame.motion.y * 0.003);
                }
                let mut movement = Vec3::ZERO;
                for (key, direction) in [
                    (KeyCode::KeyW, transform.forward()),
                    (KeyCode::KeyS, transform.back()),
                    (KeyCode::KeyA, transform.left()),
                    (KeyCode::KeyD, transform.right()),
                    (KeyCode::KeyQ, -Vec3::Z),
                    (KeyCode::KeyE, Vec3::Z),
                ] {
                    if frame.input_frame.keys.pressed(key) {
                        movement += direction;
                    }
                }
                let speed = if frame.input_frame.keys.pressed(KeyCode::ShiftLeft) {
                    1200.0
                } else {
                    200.0
                };
                transform.translation +=
                    movement.normalize_or_zero() * speed * frame.time.delta_secs();
            }
            state.free = Some(transform);
            transform
        }
        CameraMode::Dolly => {
            let frame_idx = playback.presented_frame();
            let pose = match level.and_then(|level| level.content.atlas()) {
                Some(atlas) => state.project.camera_at_in_atlas(frame_idx, atlas),
                None => state.project.camera_at(frame_idx),
            };
            if let Some((transform, fov)) = pose {
                state.fov = fov;
                transform
            } else {
                current
            }
        }
        CameraMode::Chase => {
            let Some(pose) =
                render_frontend::presentation_anim::occupancy::third_person::third_person_camera(
                    presented,
                    sim::ClientId(state.project.player),
                    collision.0.as_deref(),
                )
            else {
                return;
            };
            render_frontend::scene::transform_from_iw_view(pose)
        }
        CameraMode::Attached => {
            let mut transform = state.free.unwrap_or(current);
            let target = state.project.attached_entity;
            if let Some(projectile) = presented.snapshot().and_then(|snapshot| {
                snapshot
                    .projectiles
                    .iter()
                    .find(|p| target == Some(p.entnum))
            }) {
                transform.translation = Vec3::from_array(projectile.origin_at(clock.time()));
                state.free = Some(transform);
            } else {
                state.status = "Attached object unavailable; holding camera.".into();
            }
            transform
        }
        CameraMode::FirstPerson => return,
    };
    let world = (mode == CameraMode::Dolly)
        .then(|| state.project.camera_world_at(playback.presented_frame()))
        .flatten();
    let world_count = level
        .and_then(|level| level.content.atlas())
        .map_or(1, |atlas| atlas.worlds.len());
    if world.is_some_and(|world| world >= world_count) {
        state.status = "Camera waypoint refers to a missing scene world.".into();
        return;
    }
    camera.view_override = Some(CameraView {
        transform,
        horizontal_fov: state.fov,
        world,
    });
    presented.set_external_camera(true);
}

pub fn publish_editor_state(
    theater: &TheaterState,
    frame: &mut FrameState,
    scene: &mut RenderSceneState,
    replay: &ReplayState,
) {
    let state = &theater.editor;
    let browser_open = theater.browser.open;
    let screen = frame.screen;
    let playback = replay.playback.is_some();
    let overlay = (browser_open && screen == AppScreen::MainMenu)
        || (state.active && playback && screen == AppScreen::InGame);
    let hud = !state.active || !playback || state.show_hud;
    let pointer = state.active && playback && state.show_controls;
    frame.ui_overlay_input.0 = overlay;
    frame.hud_draw.0 = hud;
    frame.ui_pointer_free.0 = pointer;
    if !playback {
        scene.sim_camera.view_override = None;
    }
}

const SEEK_BLUR: f32 = 6.0;
const SEEK_FADE_SECS: f32 = 0.5;

fn seek_cover(
    state: &mut EditorState,
    frame: &mut FrameState,
    replay: &ReplayState,
    ui_state: &mut ui::UiState,
) {
    let seeking = state.seek_task.is_some() || state.seek_loading || replay.pending_arm.in_place;
    state.seek_fade = if seeking {
        1.0
    } else {
        (state.seek_fade - frame.time.delta_secs() / SEEK_FADE_SECS).max(0.)
    };
    frame.screen_blur_request.0 = SEEK_BLUR * state.seek_fade;
    let ui: &mut NativeUi = &mut ui_state.native_ui;
    if !seeking {
        ui.set(ui::native_ui::UiCanvasSlot::TheaterSeek, None);
        return;
    }
    let Some(window) = frame.window.as_ref().map(|runtime| &runtime.window) else {
        ui.set(ui::native_ui::UiCanvasSlot::TheaterSeek, None);
        return;
    };
    let (w, h) = (window.width(), window.height());
    if ui
        .get(ui::native_ui::UiCanvasSlot::TheaterSeek)
        .as_ref()
        .is_some_and(|canvas| canvas.width == w && canvas.height == h)
    {
        return;
    }
    let mut canvas = Canvas::new(w, h);
    canvas.rect([0., 0., w, h], [0., 0., 0., 0.25]);
    let label = "Seeking…";
    canvas.text(
        [
            (w - text_width(&ui_state.font.0, 28., label)) * 0.5,
            (h - 28.) * 0.5,
        ],
        28.,
        [1.; 4],
        label,
    );
    ui.set(
        ui::native_ui::UiCanvasSlot::TheaterSeek,
        Some(Arc::new(canvas)),
    );
}

fn editor_clock_text(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

#[derive(Clone, Debug)]
enum EditorControl {
    Action(EditorAction),
    Timeline,
}

#[derive(Default)]
pub(crate) struct EditorView {
    controls: Vec<Control<EditorControl>>,
    selected: usize,
    cursor: Option<Vec2>,
}

impl EditorView {
    pub(crate) fn navigate(
        &mut self,
        state: &mut EditorState,
        direction: Vec2,
        tab: Option<bool>,
        cursor: Option<Vec2>,
        click: bool,
        activate: bool,
    ) {
        if self.controls.is_empty() {
            return;
        }
        self.selected = self.selected.min(self.controls.len() - 1);
        if cursor != self.cursor || click {
            if let Some(cursor) = cursor
                && let Some(index) = hit(&self.controls, cursor.to_array())
            {
                self.selected = index;
                if click {
                    let control = &self.controls[index];
                    match &control.action {
                        EditorControl::Action(action) => state.actions.push(action.clone()),
                        EditorControl::Timeline => {
                            let fraction =
                                ((cursor.x - control.rect[0]) / control.rect[2]).clamp(0., 1.);
                            let target = (fraction as f64
                                * state.info.frames.saturating_sub(1) as f64)
                                .round() as u64;
                            state.actions.push(EditorAction::Seek(target));
                        }
                    }
                }
            }
            self.cursor = cursor;
        }
        if matches!(self.controls[self.selected].action, EditorControl::Timeline)
            && direction.x != 0.
        {
            state.actions.push(EditorAction::Skip(if direction.x < 0. {
                -100
            } else {
                100
            }));
        } else if direction != Vec2::ZERO
            && let Some(index) = directional(&self.controls, self.selected, direction.to_array())
        {
            self.selected = index;
        }
        if let Some(backward) = tab {
            self.selected = if backward {
                (self.selected + self.controls.len() - 1) % self.controls.len()
            } else {
                (self.selected + 1) % self.controls.len()
            };
        }
        if activate {
            state
                .actions
                .push(match &self.controls[self.selected].action {
                    EditorControl::Action(action) => action.clone(),
                    EditorControl::Timeline => EditorAction::Pause,
                });
        }
    }
}

const WHITE: [f32; 4] = [1.; 4];
const ACCENT: [f32; 4] = [0.85, 0.87, 0.45, 1.];
const BLUE: [f32; 4] = [0.3, 0.7, 1., 1.];

struct EditorLayout<'a> {
    canvas: Canvas,
    font: &'a NativeUiFont,
    controls: Vec<Control<EditorControl>>,
    selected: usize,
    left: f32,
    width: f32,
    y: f32,
}

impl EditorLayout<'_> {
    fn label(&mut self, text: impl AsRef<str>, size: f32, color: [f32; 4]) {
        let text = self.fit(text.as_ref(), size, self.width);
        self.canvas.text([self.left, self.y], size, color, text);
        self.y += size + 6.;
    }
    fn fit(&self, text: &str, size: f32, width: f32) -> String {
        let mut text = text.to_owned();
        while !text.is_empty() && text_width(&self.font.0, size, &text) > width {
            text.pop();
        }
        text
    }
    fn control(&mut self, rect: [f32; 4], action: EditorControl, color: [f32; 4]) {
        if self.controls.len() == self.selected {
            self.canvas.rect(
                [rect[0] - 2., rect[1] - 2., rect[2] + 4., rect[3] + 4.],
                [0.8, 0.85, 0.35, 1.],
            );
        }
        self.canvas.rect(rect, color);
        self.controls.push(Control { rect, action });
    }
    fn buttons(
        &mut self,
        buttons: impl IntoIterator<Item = (&'static str, EditorAction)>,
        size: f32,
    ) {
        let gap = 5.;
        let height = size + 12.;
        let mut x = self.left;
        for (title, action) in buttons {
            let w = (text_width(&self.font.0, size, title) + 14.).min(self.width);
            if x > self.left && x + w > self.left + self.width {
                x = self.left;
                self.y += height + gap;
            }
            self.control(
                [x, self.y, w, height],
                EditorControl::Action(action),
                [0.14, 0.17, 0.18, 0.94],
            );
            let label = self.fit(title, size, (w - 8.).max(0.));
            self.canvas.text([x + 7., self.y + 6.], size, WHITE, label);
            x += w + gap;
        }
        self.y += height + gap;
    }
    fn timeline(&mut self, state: &EditorState, frame: u64, seconds: f64) {
        self.y += 28.;
        let y = self.y;
        let rect = [self.left, y, self.width, 18.];
        self.control(rect, EditorControl::Timeline, [0.02, 0.025, 0.02, 0.9]);
        let pos = |frame: u64| {
            self.left
                + self.width
                    * (frame as f32 / state.info.frames.saturating_sub(1).max(1) as f32)
                        .clamp(0., 1.)
        };
        for event in &state.info.events {
            let color = if event.victim == state.project.player {
                [0.95, 0.2, 0.15, 1.]
            } else if event.attacker == Some(state.project.player) {
                [0.4, 0.95, 0.2, 1.]
            } else {
                continue;
            };
            self.canvas.rect([pos(event.frame), y, 2., 18.], color);
        }
        for key in &state.project.cameras {
            self.canvas.rect([pos(key.frame), y, 4., 18.], BLUE);
        }
        for &frame in &state.project.bookmarks {
            self.canvas
                .rect([pos(frame), y, 3., 10.], [0.9, 0.8, 0.1, 1.]);
        }
        let x = pos(frame);
        self.canvas.rect([x, y, 2., 18.], WHITE);
        let label = editor_clock_text(seconds);
        self.canvas.text(
            [
                (x - 20.).clamp(self.left, (self.left + self.width - 46.).max(self.left)),
                y - 26.,
            ],
            20.,
            WHITE,
            label,
        );
        self.y += 24.;
    }
}

fn draw_editor(
    state: &EditorState,
    frame: &FrameState,
    replay: &ReplayState,
    ui_state: &mut ui::UiState,
    view: &mut EditorView,
) {
    let playback = replay.playback.as_ref();
    let ui: &mut NativeUi = &mut ui_state.native_ui;
    let show = state.active
        && state.show_controls
        && playback.is_some()
        && frame.screen == AppScreen::InGame;
    if !show {
        view.controls.clear();
        ui.set(ui::native_ui::UiCanvasSlot::Theater, None);
        return;
    }
    let Some(window) = frame.window.as_ref().map(|runtime| &runtime.window) else {
        view.controls.clear();
        ui.set(ui::native_ui::UiCanvasSlot::Theater, None);
        return;
    };
    let (w, h) = (window.width(), window.height());
    if w < 80. || h < 80. {
        view.controls.clear();
        ui.set(ui::native_ui::UiCanvasSlot::Theater, None);
        return;
    }
    let playback = playback.unwrap();
    let frame = playback.ticks().saturating_sub(1);
    let seconds = frame as f64 * net::AUTHORITY_MS as f64 / 1000.;
    let duration = state.info.frames as f64 * net::AUTHORITY_MS as f64 / 1000.;
    let camera_name = match state.project.camera_mode {
        CameraMode::FirstPerson => "1ST PERSON",
        CameraMode::Chase => "CHASE",
        CameraMode::Free => "FREE CAMERA",
        CameraMode::Dolly => "DOLLY",
        CameraMode::Attached => "ATTACHED",
    };
    let label = format!(
        "{} · PLAYER {}    MODE: Film Editor · {} {:.2}×{}",
        camera_name,
        state.project.player,
        if playback.ended {
            "END"
        } else if playback.control.paused {
            "PAUSED"
        } else {
            "PLAY"
        },
        playback.control.rate,
        if state.capture_start.is_some() {
            " · RECORDING"
        } else {
            ""
        }
    );
    let left = w * 0.12 + 12.;
    let width = (w * 0.76 - 24.).max(1.);
    let mut layout = EditorLayout {
        canvas: Canvas::new(w, h),
        font: &ui_state.font,
        controls: Vec::new(),
        selected: view.selected,
        left,
        width,
        y: 12.,
    };
    layout.label(
        "F4 / Start  Toggle Controls       F2 / North  Toggle HUD",
        18.,
        ACCENT,
    );
    layout.label(label, 17., WHITE);
    layout.timeline(state, frame, seconds);
    layout.label(format!("{} · Green: events   Red: other events · D-pad: navigate · A / Enter: select · B / Esc: exit",editor_clock_text(duration)),14.,ACCENT);
    layout.buttons(
        [
            ("CAMERA", EditorAction::Perspective),
            ("|<", EditorAction::Seek(0)),
            ("<|", EditorAction::Event(false)),
            ("PLAY / PAUSE", EditorAction::Pause),
            ("STEP >", EditorAction::Step),
            (">>", EditorAction::Rate(4.)),
            ("|>", EditorAction::Event(true)),
            ("RECORD", EditorAction::Record),
            ("SCREENSHOT", EditorAction::Screenshot),
            ("TOOLS", EditorAction::Tools),
            ("EXIT", EditorAction::Exit),
        ],
        12.,
    );
    if state.show_tools {
        layout.label(&state.status, 14., WHITE);
        layout.buttons(
            [
                ("|<", EditorAction::Seek(0)),
                ("< event", EditorAction::Event(false)),
                ("Pause / Play", EditorAction::Pause),
                ("Step", EditorAction::Step),
                ("event >", EditorAction::Event(true)),
                (
                    "First person",
                    EditorAction::CameraMode(CameraMode::FirstPerson),
                ),
                ("Chase", EditorAction::CameraMode(CameraMode::Chase)),
                ("Free camera", EditorAction::CameraMode(CameraMode::Free)),
                ("Camera key", EditorAction::CameraKey),
                ("Dolly", EditorAction::Dolly),
                ("Remove key", EditorAction::DeleteCamera),
                ("Attach object", EditorAction::AttachNext),
                ("FOV −", EditorAction::Fov(-5.)),
                ("FOV +", EditorAction::Fov(5.)),
                ("Bookmark", EditorAction::Bookmark),
                ("0.25×", EditorAction::Rate(0.25)),
                ("1×", EditorAction::Rate(1.)),
                ("4×", EditorAction::Rate(4.)),
                ("Player", EditorAction::Player(true)),
                ("Record", EditorAction::Record),
                ("Screenshot", EditorAction::Screenshot),
                ("Highlight reel", EditorAction::Highlights),
                ("Preview cuts", EditorAction::Preview),
                ("Save project", EditorAction::Save),
                ("Load project", EditorAction::Load),
                ("Exit", EditorAction::Exit),
            ],
            15.,
        );
        for (index, segment) in state
            .project
            .segments
            .iter()
            .enumerate()
            .skip(state.cut_page * 3)
            .take(3)
        {
            layout.label(
                format!(
                    "Cut {index}: {:.2}–{:.2}s",
                    segment.start as f64 * 0.05,
                    segment.end as f64 * 0.05
                ),
                14.,
                WHITE,
            );
            let name = format!(
                "{}-cut-{index}",
                state
                    .path
                    .as_ref()
                    .and_then(|p| p.file_stem())
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_else(|| "film".into())
            );
            layout.buttons(
                [
                    ("Go", EditorAction::Seek(segment.start)),
                    ("Set start", EditorAction::Trim(index, true)),
                    ("Set end", EditorAction::Trim(index, false)),
                    (
                        "Move up",
                        EditorAction::Move(index, index.saturating_sub(1)),
                    ),
                    ("Delete", EditorAction::Delete(index)),
                    ("Export demo", EditorAction::Export(name, index)),
                ],
                13.,
            );
        }
        for (index, key) in state
            .project
            .cameras
            .iter()
            .enumerate()
            .skip(state.camera_page * 3)
            .take(3)
        {
            layout.label(
                format!(
                    "Waypoint {index}: {:.2}s · {:.0}°",
                    key.frame as f64 * 0.05,
                    key.fov
                ),
                14.,
                BLUE,
            );
            layout.buttons(
                [
                    ("Edit pose", EditorAction::EditCamera(key.frame)),
                    ("Update pose", EditorAction::UpdateCamera(key.frame)),
                    ("Set time", EditorAction::RetimeCamera(key.frame)),
                    ("Delete waypoint", EditorAction::RemoveCamera(key.frame)),
                ],
                13.,
            );
        }
        if state.project.cameras.len() > 3 {
            layout.buttons(
                [
                    ("Earlier waypoints", EditorAction::CameraPage(false)),
                    ("More waypoints", EditorAction::CameraPage(true)),
                ],
                13.,
            );
        }
        if state.project.segments.len() > 3 {
            layout.buttons(
                [
                    ("Earlier cuts", EditorAction::CutPage(false)),
                    ("More cuts", EditorAction::CutPage(true)),
                ],
                13.,
            );
        }
    }
    // Scale the whole panel uniformly on smaller windows so all controls remain
    // visible and hit regions stay aligned with the painted rectangles.
    let panel_h = layout.y + 6.;
    let scale = ((h - 40.) / panel_h).clamp(0.1, 1.);
    let panel_w = (width + 24.) * scale;
    let x0 = (w - panel_w) * 0.5;
    let y0 = h - 25. - panel_h * scale;
    let tx = |x: f32| x0 + (x - (left - 12.)) * scale;
    let ty = |y: f32| y0 + y * scale;
    let mut canvas = Canvas::new(w, h);
    canvas.rect([x0, y0, panel_w, panel_h * scale], [0., 0., 0., 0.58]);
    use ui::native_ui::canvas::Draw;
    for draw in layout.canvas.draws {
        match draw {
            Draw::Rect { rect, colour } => canvas.rect(
                [tx(rect[0]), ty(rect[1]), rect[2] * scale, rect[3] * scale],
                colour,
            ),
            Draw::Text {
                origin,
                size,
                colour,
                value,
            } => canvas.text([tx(origin[0]), ty(origin[1])], size * scale, colour, value),
            Draw::Image {
                rect,
                tint,
                texture,
            } => canvas.image(
                [tx(rect[0]), ty(rect[1]), rect[2] * scale, rect[3] * scale],
                tint,
                texture,
            ),
        }
    }
    for control in &mut layout.controls {
        let [x, y, w, h] = control.rect;
        control.rect = [tx(x), ty(y), w * scale, h * scale];
    }
    view.selected = view.selected.min(layout.controls.len().saturating_sub(1));
    view.controls = layout.controls;
    ui.set(ui::native_ui::UiCanvasSlot::Theater, Some(Arc::new(canvas)));
}

fn arm_capture(state: &mut EditorState, paths: Vec<PathBuf>) -> Result<(), String> {
    if state.capture.is_some() {
        return Err("a screenshot is still being saved".into());
    }
    state.capture = Some(CleanCapture {
        paths,
        controls: state.show_controls,
        hud: state.show_hud,
        frames_left: 2,
        queued: false,
    });
    state.show_controls = false;
    state.show_hud = false;
    Ok(())
}

#[derive(Default)]
pub struct PreviewCaptureRuntime {
    previous: Option<PathBuf>,
    played: Option<PathBuf>,
    events: frame::journal::JournalCursor,
}

impl PreviewCaptureRuntime {
    pub fn update(
        theater: &mut TheaterState,
        frame: &FrameState,
        net: &net::NetState,
        render: &mut render_frontend::composition::RenderState,
        replay: &ReplayState,
        console: &console::ConsoleDomain,
    ) {
        let TheaterState {
            editor,
            preview_capture,
            ..
        } = theater;
        preview_capture.capture(
            editor,
            &mut render.capture_queue,
            console.state.open,
            &replay.session,
            replay.playback.as_ref(),
            Some(&net.game_active),
            frame.launch_identity.as_ref().map(|id| id.get()),
            &console.command_journal,
        );
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "Explicit references replace World lookup."
    )]
    fn capture(
        &mut self,
        state: &mut EditorState,
        capture: &mut render_frontend::composition::diag::capture::CaptureQueue,
        console_open: bool,
        recorder: &replay::ReplaySession,
        playback: Option<&replay::ReplayPlayback>,
        active: Option<&net::GameActive>,
        identity: Option<&frame::LaunchIdentity>,
        events: &console::ConsoleCommandJournal,
    ) {
        if let Some(clean) = state.capture.as_mut() {
            if clean.frames_left > 0 {
                clean.frames_left -= 1;
            } else if !clean.queued && !console_open {
                for path in &clean.paths {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    capture.push(
                        render_frontend::composition::diag::capture::CaptureRequest {
                            path: path.clone(),
                            exit_after_capture: false,
                            any_screen: false,
                        },
                    );
                }
                clean.queued = true;
            } else if clean.queued && capture.owed_at_exit() == (0, 0) {
                let controls = clean.controls;
                let hud = clean.hud;
                state.show_controls = controls;
                state.show_hud = hud;
                state.capture = None;
            }
        }
        if !console_open
            && state.capture.is_none()
            && let Some(playback) = playback
            && state.active
            && active.is_some_and(|active| active.0)
            && self.played.as_deref() != Some(playback.path())
        {
            let path = playback.path().to_path_buf();
            if !path.with_extension("png").is_file() {
                let _ = arm_capture(state, vec![path.with_extension("png")]);
            }
            self.played = Some(path);
        }
        if playback.is_none() {
            self.played = None;
        }
        if let Some(recording) = recorder.0.as_ref() {
            if !console_open && self.previous.as_deref() != Some(recording.path()) {
                let path = recording.path().to_path_buf();
                capture.push(
                    render_frontend::composition::diag::capture::CaptureRequest {
                        path: path.with_extension("png"),
                        exit_after_capture: false,
                        any_screen: false,
                    },
                );
                self.previous = Some(path);
            }
        } else {
            self.previous = None;
        }
        for event in events.read(&mut self.events) {
            if event.name == "clip"
                && event.args.is_empty()
                && let Some(identity) = identity
            {
                let path = replay::resolve_playback_path(&identity.artifacts, "LATEST");
                if path.is_file() {
                    capture.push(
                        render_frontend::composition::diag::capture::CaptureRequest {
                            path: path.with_extension("png"),
                            exit_after_capture: false,
                            any_screen: false,
                        },
                    );
                }
            }
        }
    }
}
