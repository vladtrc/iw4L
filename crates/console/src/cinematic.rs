use frame::FrameState;
use frame::controller::GamepadButton;
use frame::input::KeyCode;
use render_gpu::resources::wgpu as rr;
use render_frontend::scene::RenderSceneState;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use ui::native_ui::{NativeTexture, NativeUi, TextureHandle, TextureUpload, canvas::Canvas};

use crate::{ConsoleCommand, ConsoleDomain, ConsoleRegistry};

const QUEUE: usize = 8;

enum Msg {
    Frame(f64, Vec<u8>),
    Failed(String),
}

pub(crate) struct Cinematic {
    frames: std::sync::Mutex<Receiver<Msg>>,
    recycle: SyncSender<Vec<u8>>,
    stop: Arc<AtomicBool>,
    image: TextureHandle,
    fullscreen: bool,
    clock: Option<audio::PcmClock>,
    audio_sync: Option<(u64, std::time::Instant)>,
    last_now: f64,
    started: Option<std::time::Instant>,
    pending: Option<(f64, Vec<u8>)>,
    console_was_open: bool,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Console,
    Script { request_id: u64 },
    Load,
}

#[derive(Default)]
pub(crate) struct ScriptPlayback {
    shown: Option<sim::ScriptCinematic>,
    finished: Option<u64>,
}

fn remove_cinematic(
    cinematic: &mut Option<Cinematic>,
    playback: &mut ScriptPlayback,
    load_cinematic_playing: &mut bool,
) {
    if let Some(c) = cinematic.take() {
        if let Kind::Script { request_id } = c.kind {
            playback.finished = Some(request_id);
        }
        if matches!(c.kind, Kind::Load) {
            *load_cinematic_playing = false;
        }
    }
}

impl Drop for Cinematic {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

pub(crate) fn register(registry: &mut ConsoleRegistry) {
    let names: Vec<String> = video_dirs()
        .iter()
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flatten()
        .filter_map(|e| {
            let path = e.ok()?.path();
            path.extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("bik"))
                .then(|| path.file_stem()?.to_str().map(str::to_owned))?
        })
        .chain(std::iter::once("stop".to_owned()))
        .collect();
    registry.register(
        crate::CommandSpec::new("cinematic")
            .usage("cinematic <name>|stop — play video/<name>.bik fullscreen")
            .arg(crate::StaticCompleter::new(names)),
    );
    registry.register(
        crate::CommandSpec::new("skipvideo")
            .usage("skipvideo — skip the current briefing or cinematic"),
    );
}

fn video_dirs() -> Vec<PathBuf> {
    asset_transport::games_root()
        .map(|root| asset_transport::video_dirs(&root.0))
        .unwrap_or_else(|_| Vec::new())
}

fn find_video(name: &str) -> Option<PathBuf> {
    let file = format!("{}.bik", name.trim_end_matches(".bik"));
    video_dirs()
        .into_iter()
        .map(|d| d.join(&file))
        .find(|p| p.is_file())
}

pub(crate) fn route(
    commands: &[ConsoleCommand],
    frame: &mut FrameState,
    scene: &RenderSceneState,
    audio: &audio::AudioState,
    console: &mut ConsoleDomain,
) {
    for cmd in commands {
        if !matches!(cmd.name.as_str(), "cinematic" | "skipvideo") {
            continue;
        }
        let msg = match (cmd.name.as_str(), cmd.args.as_slice()) {
            ("skipvideo", []) => {
                if console.cinematic.is_some() {
                    remove_cinematic(
                        &mut console.cinematic,
                        &mut console.script_playback,
                        &mut frame.load_cinematic_playing,
                    );
                    "video skipped".to_owned()
                } else {
                    "skipvideo: no video playing".to_owned()
                }
            }
            ("skipvideo", _) => "usage: skipvideo".to_owned(),
            ("cinematic", [arg]) if arg == "stop" => {
                remove_cinematic(
                    &mut console.cinematic,
                    &mut console.script_playback,
                    &mut frame.load_cinematic_playing,
                );
                "cinematic stopped".to_owned()
            }
            ("cinematic", [name]) => match find_video(name) {
                None => format!("cinematic: video/{name}.bik not found"),
                Some(path) => {
                    remove_cinematic(
                        &mut console.cinematic,
                        &mut console.script_playback,
                        &mut frame.load_cinematic_playing,
                    );
                    match start(
                        &path,
                        &mut console.cinematic,
                        scene,
                        audio.runtime.as_ref(),
                        Kind::Console,
                    ) {
                        Ok(info) => info,
                        Err(e) => format!("cinematic: {e}"),
                    }
                }
            },
            _ => "usage: cinematic <name>|stop".to_owned(),
        };
        console.echo_line(msg);
    }
}

fn start(
    path: &Path,
    slot: &mut Option<Cinematic>,
    scene: &RenderSceneState,
    audio: Option<&audio::AudioRuntime>,
    kind: Kind,
) -> Result<String, bink::Error> {
    start_looped(path, slot, scene, audio, kind, false, true)
}

fn start_looped(
    path: &Path,
    slot: &mut Option<Cinematic>,
    scene: &RenderSceneState,
    audio: Option<&audio::AudioRuntime>,
    kind: Kind,
    looped: bool,
    fullscreen: bool,
) -> Result<String, bink::Error> {
    let bink = bink::Bink::open(path)?;
    let h = *bink.header();
    let (w, hh) = (h.width, h.height);

    let device = scene
        .device()
        .ok_or_else(|| bink::Error::Io(std::io::Error::other("GPU unavailable")))?;
    let queue = scene
        .queue()
        .ok_or_else(|| bink::Error::Io(std::io::Error::other("GPU queue unavailable")))?;
    let limit = device.wgpu_device().limits().max_texture_dimension_2d;
    if w == 0 || hh == 0 || w > limit || hh > limit {
        return Err(bink::Error::Io(std::io::Error::other(
            "unsupported video dimensions",
        )));
    }
    let size = usize::try_from(u64::from(w) * u64::from(hh) * 4).map_err(|_| {
        bink::Error::Io(std::io::Error::other(
            "video dimensions exceed address space",
        ))
    })?;
    let handle = NativeTexture::upload(
        device.wgpu_device(),
        queue,
        TextureUpload {
            descriptor: rr::TextureDescriptor {
                label: Some("streamed video"),
                size: rr::Extent3d {
                    width: w,
                    height: hh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: rr::TextureDimension::D2,
                format: rr::TextureFormat::Rgba8UnormSrgb,
                usage: rr::TextureUsages::TEXTURE_BINDING | rr::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            data: Some(vec![0; size]),
            data_order: Default::default(),
            view: None,
            sampler: None,
            retain_cpu: false,
        },
    );

    let (frames_tx, frames) = std::sync::mpsc::sync_channel(QUEUE);
    let (recycle, recycle_rx) = std::sync::mpsc::sync_channel(QUEUE + 2);
    let stop = Arc::new(AtomicBool::new(false));
    let stream = h.audio.and(audio).map(audio::AudioRuntime::open_stream);
    let clock = stream.as_ref().map(audio::PcmStream::clock);
    let thread_stop = stop.clone();
    let again = looped.then(|| path.to_owned());
    std::thread::Builder::new()
        .name("iw4l-bink".into())
        .spawn(move || {
            decode(
                bink,
                again,
                size,
                stream,
                frames_tx,
                recycle_rx,
                &thread_stop,
            );
        })
        .map_err(bink::Error::Io)?;

    *slot = Some(Cinematic {
        frames: frames.into(),
        recycle,
        stop,
        image: handle,
        fullscreen,
        clock,
        audio_sync: None,
        last_now: 0.0,
        started: None,
        pending: None,
        console_was_open: true,
        kind,
    });
    let fps = f64::from(h.fps_num) / f64::from(h.fps_den);
    let sound = match h.audio {
        Some(a) => format!("{} Hz {}ch", a.rate, a.channels),
        None => "no audio".to_owned(),
    };
    Ok(format!(
        "cinematic: {} {w}x{hh} {fps:.2} fps, {} frames, {sound}",
        path.display(),
        h.frames
    ))
}

fn decode(
    mut bink: bink::Bink,
    again: Option<PathBuf>,
    size: usize,
    mut stream: Option<audio::PcmStream>,
    frames: SyncSender<Msg>,
    recycle: Receiver<Vec<u8>>,
    stop: &AtomicBool,
) {
    let h = *bink.header();
    let frame_time = f64::from(h.fps_den) / f64::from(h.fps_num);
    let mut resample = h.audio.map(|a| Resampler::new(a.rate, a.channels as usize));
    let (mut pcm, mut stereo) = (Vec::new(), Vec::new());
    for index in 0.. {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        pcm.clear();
        let mut next = bink.next_frame(&mut pcm);
        if let (Ok(false), Some(path)) = (&next, &again) {
            next = bink::Bink::open(path).and_then(|reopened| {
                bink = reopened;
                bink.next_frame(&mut pcm)
            });
        }
        match next {
            Ok(true) => {}
            Ok(false) => {
                if let Some(stream) = &stream {
                    while !stream.is_empty() && !stop.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
                return;
            }
            Err(e) => {
                let _ = frames.send(Msg::Failed(e.to_string()));
                return;
            }
        }
        if let (Some(stream), Some(r)) = (&mut stream, &mut resample) {
            stereo.clear();
            r.run(&pcm, &mut stereo);
            let mut rest = stereo.as_slice();
            while !rest.is_empty() && !stop.load(Ordering::Relaxed) {
                rest = &rest[stream.push(rest) * 2..];
                if !rest.is_empty() {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        }
        let mut rgba = recycle.try_recv().unwrap_or_else(|_| vec![0; size]);
        bink.rgba(&mut rgba);
        if frames
            .send(Msg::Frame(f64::from(index) * frame_time, rgba))
            .is_err()
        {
            return;
        }
    }
}

struct Resampler {
    step: f64,
    pos: f64,
    channels: usize,
    prev: [f32; 2],
}

impl Resampler {
    fn new(rate: u32, channels: usize) -> Self {
        Self {
            step: f64::from(rate) / f64::from(audio::SAMPLE_RATE),
            pos: 0.0,
            channels,
            prev: [0.0; 2],
        }
    }

    fn run(&mut self, input: &[f32], out: &mut Vec<f32>) {
        let n = input.len() / self.channels;
        if n == 0 {
            return;
        }
        let frame = |i: isize| -> [f32; 2] {
            if i < 0 {
                self.prev
            } else {
                let at = i as usize * self.channels;
                [input[at], input[at + self.channels - 1]]
            }
        };
        while self.pos < (n - 1) as f64 {
            let i = self.pos.floor();
            let t = (self.pos - i) as f32;
            let (a, b) = (frame(i as isize), frame(i as isize + 1));
            out.extend([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
            self.pos += self.step;
        }
        self.prev = frame(n as isize - 1);
        self.pos -= n as f64;
    }
}

pub(crate) fn tick(
    frame: &mut FrameState,
    scene: &RenderSceneState,
    session: &session::SessionState,
    console: &mut ConsoleDomain,
) {
    let Some(c) = console.cinematic.as_mut() else {
        return;
    };
    let skippable = match c.kind {
        Kind::Console => true,
        Kind::Script { .. } => false,
        Kind::Load => session.readiness_policy.presentation_allowed,
    };
    let skip = !c.console_was_open
        && !console.state.open
        && skippable
        && (frame
            .input_frame
            .keys
            .any_just_pressed([KeyCode::Escape, KeyCode::Enter, KeyCode::Space])
            || frame
                .gamepads
                .iter()
                .any(|p| p.any_just_pressed([GamepadButton::South, GamepadButton::Start])));
    c.console_was_open = console.state.open;

    let raw_now = if let Some(clock) = c.clock.clone() {
        let frames = clock.played_frames();
        let instant_now = std::time::Instant::now();
        if frames > 0 {
            let (last_frames, last_time) = c.audio_sync.get_or_insert((frames, instant_now));
            let extra = if *last_frames != frames {
                *last_frames = frames;
                *last_time = instant_now;
                0.0
            } else {
                instant_now.duration_since(*last_time).as_secs_f64()
            };
            clock.played_seconds() + extra
        } else if c
            .started
            .is_some_and(|t| t.elapsed() > std::time::Duration::from_millis(500))
        {
            c.started.unwrap().elapsed().as_secs_f64()
        } else {
            0.0
        }
    } else {
        c.started.map_or(0.0, |t| t.elapsed().as_secs_f64())
    };
    c.last_now = c.last_now.max(raw_now);
    let now = c.last_now;
    let mut newest = None;
    let mut ended = skip;
    loop {
        let next = match c.pending.take() {
            Some(f) => f,
            None => match c
                .frames
                .get_mut()
                .unwrap_or_else(|e| e.into_inner())
                .try_recv()
            {
                Ok(Msg::Frame(pts, rgba)) => (pts, rgba),
                Ok(Msg::Failed(e)) => {
                    console
                        .state
                        .echo(format!("cinematic: {e}"), console.settings.log_capacity);
                    ended = true;
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    ended = match c.kind {
                        Kind::Load => skippable,
                        _ => newest.is_none(),
                    };
                    break;
                }
            },
        };
        if c.started.is_some() && next.0 > now {
            c.pending = Some(next);
            break;
        }
        c.started.get_or_insert_with(std::time::Instant::now);
        if let Some((_, old)) = newest.replace(next) {
            let _ = c.recycle.try_send(old);
        }
    }
    if let Some((_, rgba)) = newest {
        if let Some(queue) = scene.queue()
            && scene
                .device()
                .is_some_and(|device| c.image.belongs_to(device.wgpu_device()))
        {
            let extent = c.image.texture.size();
            queue.write_texture(
                c.image.texture.as_image_copy(),
                &rgba,
                rr::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(extent.width * 4),
                    rows_per_image: Some(extent.height),
                },
                extent,
            );
        }
        let _ = c.recycle.try_send(rgba);
    }
    if ended {
        remove_cinematic(
            &mut console.cinematic,
            &mut console.script_playback,
            &mut frame.load_cinematic_playing,
        );
    }
}

pub(crate) fn sync_script_cinematic(
    frame: &mut FrameState,
    net: &mut net::NetState,
    audio: &audio::AudioState,
    scene: &RenderSceneState,
    console: &mut ConsoleDomain,
) {
    let current = net
        .authority_world
        .as_ref()
        .and_then(|authority| authority.0.cinematic());
    let local = net.local_present_client.0;
    if let Some(request_id) = console.script_playback.finished
        && (current
            .as_ref()
            .is_none_or(|request| request.request_id != request_id)
            || frame.role == frame::RuntimeRole::Replay
            || current
                .as_ref()
                .is_some_and(|request| request.completion_client != local)
            || net
                .action_inbox
                .push(local, sim::ClientAction::CinematicDone { request_id })
                .is_ok())
    {
        console.script_playback.finished = None;
    }
    if current == console.script_playback.shown {
        return;
    }
    if console
        .cinematic
        .as_ref()
        .is_some_and(|c| current.is_some() || matches!(c.kind, Kind::Script { .. }))
    {
        remove_cinematic(
            &mut console.cinematic,
            &mut console.script_playback,
            &mut frame.load_cinematic_playing,
        );
    }
    if let Some(next) = &current {
        match find_video(&next.name) {
            None => {
                diag::warn!(Console, "cinematic: video/{}.bik not found", next.name);
                console.script_playback.finished = Some(next.request_id);
            }
            Some(path) => match start_looped(
                &path,
                &mut console.cinematic,
                scene,
                audio.runtime.as_ref(),
                Kind::Script {
                    request_id: next.request_id,
                },
                next.looped,
                next.fullscreen,
            ) {
                Ok(info) => diag::info!(Console, "script {info}"),
                Err(error) => {
                    diag::warn!(Console, "cinematic: {error}");
                    console.script_playback.finished = Some(next.request_id);
                }
            },
        }
    }
    console.script_playback.shown = current;
}

pub(crate) fn clear_script_cinematic(
    cinematic: &mut Option<Cinematic>,
    playback: &mut ScriptPlayback,
    load_cinematic_playing: &mut bool,
) {
    if cinematic
        .as_ref()
        .is_some_and(|c| matches!(c.kind, Kind::Script { .. }))
    {
        remove_cinematic(cinematic, playback, load_cinematic_playing);
    }
    *playback = ScriptPlayback::default();
}

pub(crate) fn start_load_cinematic(
    frame: &mut FrameState,
    net: &net::NetState,
    audio: &audio::AudioState,
    scene: &RenderSceneState,
    console: &mut ConsoleDomain,
) {
    let request = frame
        .map_load_approved
        .read(&mut console.cinematic_approved_cursor)
        .last()
        .cloned();
    if console.cinematic.as_ref().is_some_and(|c| {
        request.is_some()
            || (matches!(c.kind, Kind::Load)
                && (net.signon.phase.is_failed()
                    || frame.lifecycle.scope == frame::MatchScope::Absent))
    }) {
        remove_cinematic(
            &mut console.cinematic,
            &mut console.script_playback,
            &mut frame.load_cinematic_playing,
        );
    }
    let Some(request) = request else {
        return;
    };
    let (_, zone) = asset_transport::split_zone_key(&request.zone);
    let Some(path) = find_video(&format!("{zone}_load")) else {
        return;
    };
    match start(
        &path,
        &mut console.cinematic,
        scene,
        audio.runtime.as_ref(),
        Kind::Load,
    ) {
        Ok(info) => {
            diag::info!(Console, "briefing {info}");
            frame.load_cinematic_playing = true;
        }
        Err(e) => diag::warn!(Console, "briefing: {}: {e}", path.display()),
    }
}

// Publish separately from decoder ticks, so stopping a stream also clears the
// layer on that frame (even when no decoder resource exists).
pub(crate) fn publish_video(
    playing: Option<&Cinematic>,
    frame: &FrameState,
    ui: &mut NativeUi,
) {
    let Some(playing) = playing.filter(|p| p.fullscreen) else {
        ui.set(ui::native_ui::UiCanvasSlot::Video, None);
        return;
    };
    let Some(window) = frame.window.as_ref().map(|runtime| &runtime.window) else {
        ui.set(ui::native_ui::UiCanvasSlot::Video, None);
        return;
    };
    let (width, height) = (window.width(), window.height());
    if width <= 0. || height <= 0. {
        ui.set(ui::native_ui::UiCanvasSlot::Video, None);
        return;
    }
    if ui.get(ui::native_ui::UiCanvasSlot::Video).as_ref().is_some_and(|canvas| {
        canvas.width == width && canvas.height == height && canvas.draws.iter().any(|draw| {
            matches!(draw, ui::native_ui::canvas::Draw::Image { texture, .. } if Arc::ptr_eq(texture, &playing.image))
        })
    }) { return; }
    let extent = playing.image.texture.size();
    let scale = (width / extent.width as f32).min(height / extent.height as f32);
    let (w, h) = (extent.width as f32 * scale, extent.height as f32 * scale);
    let mut canvas = Canvas::new(width, height);
    canvas.rect([0., 0., width, height], [0., 0., 0., 1.]);
    canvas.image(
        [(width - w) * 0.5, (height - h) * 0.5, w, h],
        [1.; 4],
        playing.image.clone(),
    );
    ui.set(ui::native_ui::UiCanvasSlot::Video, Some(Arc::new(canvas)));
}
