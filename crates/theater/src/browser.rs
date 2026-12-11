use crate::native_controls::{Control, directional, hit};
use frame::{AppScreen, FrameState};
use glam::prelude::*;
use gpu_core::wgpu as rr;
use render_frontend::scene::{NativeDevice, NativeQueue, RenderSceneState};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;
use ui::native_ui::{
    NativeTexture, NativeUi, NativeUiFont, TextureHandle, TextureUpload,
    canvas::{Canvas, text_width},
};

use async_task::Task;
use futures_lite::future;
use replay::Playback;

use crate::editor::{EditorAction, EditorState};
use crate::project::inspect;

#[derive(Clone)]
struct FilmEntry {
    path: PathBuf,
    name: String,
    kind: &'static str,
    zone: String,
    frames: u64,
    error: Option<String>,
    preview: Option<PathBuf>,
    modified: SystemTime,
}

#[derive(Default)]
pub(crate) struct Browser {
    pub open: bool,
    pub(crate) actions: Vec<BrowserButton>,
    task: Option<Task<Result<Vec<FilmEntry>, String>>>,
    entries: Vec<FilmEntry>,
    page: usize,
    redraw: bool,
    needs_scan: bool,
    presented: Option<(f32, f32, usize)>,
    error: Option<String>,
    controls: Vec<Control<BrowserButton>>,
    selected: usize,
    cursor: Option<Vec2>,
    previews: Vec<Option<TextureHandle>>,
    preview_page: Option<usize>,
}

#[derive(Clone, Debug)]
pub(crate) enum BrowserButton {
    Back,
    Refresh,
    Previous,
    Next,
    Play(PathBuf),
    Unavailable,
}

pub(crate) fn run_browser_actions_and_scan(
    frame: &mut FrameState,
    browser: &mut Browser,
    editor: &mut EditorState,
) {
    browser_actions(browser, editor, &mut frame.ui_menu_request);
    scan_library(frame.launch_identity.as_ref().map(|id| id.get()), browser);
}

pub(crate) fn run_draw_browser(
    frame: &mut FrameState,
    scene: &RenderSceneState,
    ui: &mut ui::UiState,
    browser: &mut Browser,
) {
    draw_browser(
        browser,
        &ui.font,
        scene.device(),
        scene.queue(),
        frame.window.as_ref(),
        frame.screen,
        &mut frame.ui_menu_request,
        &mut ui.native_ui,
    );
}

fn preview_bytes(path: &Path) -> Option<Vec<u8>> {
    let preview = path.with_extension("png");
    let meta = preview.metadata().ok()?;
    if meta.len() > 8 * 1024 * 1024 {
        return None;
    }
    let bytes = std::fs::read(preview).ok()?;
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    (width > 0 && height > 0 && width <= 4096 && height <= 4096).then_some(bytes)
}

fn scan(root: PathBuf) -> Result<Vec<FilmEntry>, String> {
    let mut candidates = Vec::new();
    let demos = root.join("demos");
    if demos.is_dir() {
        for entry in std::fs::read_dir(demos).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.extension().is_some_and(|ext| ext == "iw4ldemo") {
                candidates.push((path, "Film"));
            }
        }
    }
    let clips = root.join("clips");
    if clips.is_dir() {
        for entry in std::fs::read_dir(clips).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.file_name() == "LATEST"
                || entry.file_type().map_err(|e| e.to_string())?.is_symlink()
            {
                continue;
            }
            let path = entry.path().join(replay::CLIP_DEMO_FILE);
            if path.is_file() {
                candidates.push((path, "Clip"));
            }
        }
    }
    let mut entries = Vec::new();
    for (path, kind) in candidates {
        let name = if kind == "Clip" {
            path.parent().and_then(Path::file_name)
        } else {
            path.file_stem()
        }
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Unnamed recording".into());
        let result = Playback::open_path(&path)
            .map_err(|e| e.to_string())
            .and_then(|p| {
                let zone = p
                    .identity()
                    .zone_name()
                    .map(str::to_owned)
                    .ok_or("recording has no map identity; re-record it to use Theater")?;
                let info = inspect(&path)?;
                if info.frames == 0 {
                    return Err("recording is empty".into());
                }
                Ok((zone, info.frames))
            });
        let (zone, frames, error) = match result {
            Ok((zone, frames)) => (zone, frames, None),
            Err(error) => (String::new(), 0, Some(error)),
        };
        entries.push(FilmEntry {
            preview: path
                .with_extension("png")
                .is_file()
                .then(|| path.with_extension("png")),
            modified: path
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH),
            path,
            name,
            kind,
            zone,
            frames,
            error,
        });
    }
    entries.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.path.cmp(&b.path))
    });
    Ok(entries)
}

fn scan_library(identity: Option<&frame::LaunchIdentity>, browser: &mut Browser) {
    if !browser.open {
        return;
    }
    if let Some(task) = browser.task.as_mut() {
        if let Some(result) = future::block_on(future::poll_once(task)) {
            browser.task = None;
            match result {
                Ok(entries) => {
                    browser.entries = entries;
                    browser.error = None;
                }
                Err(error) => {
                    browser.entries.clear();
                    browser.error = Some(error);
                }
            }
            browser.redraw = true;
        }
    } else if browser.needs_scan {
        browser.needs_scan = false;
        let Some(identity) = identity else {
            browser.error = Some("recording directory unavailable".into());
            return;
        };
        let root = identity.artifacts.clone();
        browser.task = Some(assets::spawn_load(async move { scan(root) }));
    }
}

fn browser_actions(
    browser: &mut Browser,
    editor: &mut EditorState,
    menus: &mut Vec<frame::UiMenuRequest>,
) {
    if !browser.open {
        return;
    }
    let actions = std::mem::take(&mut browser.actions);
    for action in actions {
        match action {
            BrowserButton::Back => {
                browser.open = false;
                menus.push(frame::UiMenuRequest::Close(
                    "iw4l_theater_background".into(),
                ));
                menus.push(frame::UiMenuRequest::Open("iw4l_main".into()));
            }
            BrowserButton::Refresh => {
                browser.entries.clear();
                browser.error = None;
                browser.task = None;
                browser.page = 0;
                browser.needs_scan = true;
                browser.redraw = true;
            }
            BrowserButton::Previous => {
                browser.page = browser.page.saturating_sub(1);
                browser.redraw = true;
            }
            BrowserButton::Next => {
                if (browser.page + 1) * 6 < browser.entries.len() {
                    browser.page += 1;
                    browser.redraw = true;
                }
            }
            BrowserButton::Play(path) => {
                editor.actions.push(EditorAction::Open(path));
            }
            BrowserButton::Unavailable => {}
        }
    }
}

fn preview_texture(
    entry: &FilmEntry,
    device: &NativeDevice,
    queue: &NativeQueue,
) -> Option<TextureHandle> {
    let path = entry.preview.as_ref()?;
    let bytes = preview_bytes(path)?;
    let pixels = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .ok()?
        .into_rgba8();
    let (width, height) = pixels.dimensions();
    let limit = device.wgpu_device().limits().max_texture_dimension_2d;
    if width > limit || height > limit {
        return None;
    }
    Some(NativeTexture::upload(
        device.wgpu_device(),
        queue,
        TextureUpload {
            descriptor: rr::TextureDescriptor {
                label: Some("recording preview"),
                size: rr::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: rr::TextureDimension::D2,
                format: rr::TextureFormat::Rgba8UnormSrgb,
                usage: rr::TextureUsages::TEXTURE_BINDING | rr::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            data: Some(pixels.into_raw()),
            data_order: Default::default(),
            view: None,
            sampler: None,
            retain_cpu: false,
        },
    ))
}

fn fit_text(font: &NativeUiFont, size: f32, max: f32, text: &str) -> String {
    let mut out = text.to_owned();
    while !out.is_empty() && text_width(&font.0, size, &out) > max {
        out.pop();
    }
    out
}

fn control(
    canvas: &mut Canvas,
    controls: &mut Vec<Control<BrowserButton>>,
    selected: usize,
    rect: [f32; 4],
    action: BrowserButton,
    color: [f32; 4],
) {
    if controls.len() == selected {
        canvas.rect(
            [rect[0] - 2., rect[1] - 2., rect[2] + 4., rect[3] + 4.],
            [0.8, 0.85, 0.35, 1.],
        );
    }
    canvas.rect(rect, color);
    controls.push(Control { rect, action });
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit references replace World lookup."
)]
fn draw_browser(
    browser: &mut Browser,
    font: &NativeUiFont,
    device: Option<&NativeDevice>,
    queue: Option<&NativeQueue>,
    windows: Option<&frame::window::WindowRuntime>,
    screen: AppScreen,
    menus: &mut Vec<frame::UiMenuRequest>,
    ui: &mut NativeUi,
) {
    if !browser.open || screen != AppScreen::MainMenu {
        ui.set(ui::native_ui::UiCanvasSlot::TheaterBrowser, None);
        browser.controls.clear();
        browser.presented = None;
        return;
    }
    let Some(window) = windows.map(|runtime| &runtime.window) else {
        ui.set(ui::native_ui::UiCanvasSlot::TheaterBrowser, None);
        browser.controls.clear();
        return;
    };
    let (width, height) = (window.width(), window.height());
    if width <= 0. || height <= 0. {
        ui.set(ui::native_ui::UiCanvasSlot::TheaterBrowser, None);
        return;
    }
    let invalid_device = device.is_some_and(|device| {
        browser
            .previews
            .iter()
            .flatten()
            .any(|texture| !texture.belongs_to(device.wgpu_device()))
    });
    let preview_changed = browser.preview_page != Some(browser.page) || invalid_device;
    let redraw = browser.redraw;
    let signature = (width, height, browser.selected);
    if !redraw
        && !preview_changed
        && browser.presented == Some(signature)
        && ui
            .get(ui::native_ui::UiCanvasSlot::TheaterBrowser)
            .is_some()
    {
        return;
    }
    browser.redraw = false;
    if redraw {
        menus.push(frame::UiMenuRequest::Close("iw4l_main".into()));
        menus.push(frame::UiMenuRequest::Open("iw4l_theater_background".into()));
    }
    if (redraw || preview_changed)
        && let (Some(device), Some(queue)) = (device, queue)
    {
        browser.previews = browser
            .entries
            .iter()
            .skip(browser.page * 6)
            .take(6)
            .map(|entry| preview_texture(entry, &device, &queue))
            .collect();
        browser.preview_page = Some(browser.page);
    }
    let mut canvas = Canvas::new(width, height);
    let mut controls = Vec::with_capacity(10);
    let selected = browser.selected.min(
        3 + browser
            .entries
            .iter()
            .skip(browser.page * 6)
            .take(6)
            .count(),
    );
    canvas.rect([0., 0., width, height], [0., 0., 0., 0.35]);
    canvas.text([24., 24.], 24., [1.; 4], "THEATER  /  SAVED FILMS & CLIPS");
    let bar_y = 58.;
    let mut x = 24.;
    for (label, action) in [
        ("Back", BrowserButton::Back),
        ("Refresh", BrowserButton::Refresh),
        ("Previous", BrowserButton::Previous),
        ("Next", BrowserButton::Next),
    ] {
        let w = text_width(&font.0, 16., label) + 18.;
        control(
            &mut canvas,
            &mut controls,
            selected,
            [x, bar_y, w, 30.],
            action,
            [0.15, 0.18, 0.20, 1.],
        );
        canvas.text([x + 9., bar_y + 7.], 16., [1.; 4], label);
        x += w + 10.;
    }
    canvas.text(
        [x, bar_y + 5.],
        18.,
        [1.; 4],
        format!(
            "Page {} · {} recordings",
            browser.page + 1,
            browser.entries.len()
        ),
    );
    let mut top = 102.;
    let status = if browser.task.is_some() {
        Some("Reading saved recordings…")
    } else if let Some(error) = &browser.error {
        Some(error.as_str())
    } else if browser.entries.is_empty() {
        Some("No saved recordings.")
    } else {
        None
    };
    if let Some(status) = status {
        canvas.text(
            [24., top],
            20.,
            [1.; 4],
            fit_text(&font, 20., width - 48., status),
        );
        top += 32.;
    }
    let columns = if width >= 800. {
        3
    } else if width >= 500. {
        2
    } else {
        1
    };
    let gap = 12.;
    let card_w = ((width - 48. - gap * (columns - 1) as f32) / columns as f32).max(1.);
    let available = (height - top - 24.).max(0.);
    let rows = 6usize.div_ceil(columns);
    let card_h = ((available - gap * (rows - 1) as f32) / rows as f32).clamp(60., 160.);
    for (i, entry) in browser
        .entries
        .iter()
        .skip(browser.page * 6)
        .take(6)
        .enumerate()
    {
        let x = 24. + (i % columns) as f32 * (card_w + gap);
        let y = top + (i / columns) as f32 * (card_h + gap);
        control(
            &mut canvas,
            &mut controls,
            selected,
            [x, y, card_w, card_h],
            if entry.error.is_some() {
                BrowserButton::Unavailable
            } else {
                BrowserButton::Play(entry.path.clone())
            },
            [0.02, 0.02, 0.02, 0.72],
        );
        let inner = (card_w - 24.).max(1.);
        let preview_h = (card_h - 68.).clamp(0., 80.);
        if preview_h > 0. {
            if let Some(Some(texture)) = browser.previews.get(i) {
                canvas.image(
                    [x + 12., y + 10., inner, preview_h],
                    [1.; 4],
                    texture.clone(),
                );
            } else {
                canvas.rect([x + 12., y + 10., inner, preview_h], [0.12, 0.14, 0.15, 1.]);
                canvas.text(
                    [x + 20., y + 10. + (preview_h - 16.) * 0.5],
                    16.,
                    [1.; 4],
                    fit_text(&font, 16., inner - 16., "No saved preview"),
                );
            }
        }
        let ty = y + 12. + preview_h;
        canvas.text(
            [x + 12., ty],
            15.,
            [1.; 4],
            fit_text(&font, 15., inner, &entry.name),
        );
        let detail = if let Some(error) = &entry.error {
            format!("Unavailable: {error}")
        } else {
            format!(
                "{} · {} · {:.1}s",
                entry.kind,
                entry.zone,
                entry.frames as f64 * net::AUTHORITY_MS as f64 / 1000.
            )
        };
        canvas.text(
            [x + 12., ty + 20.],
            if entry.error.is_some() { 11. } else { 15. },
            [1.; 4],
            fit_text(
                &font,
                if entry.error.is_some() { 11. } else { 15. },
                inner,
                &detail,
            ),
        );
        if entry.error.is_none() {
            canvas.text([x + 12., ty + 40.], 15., [1.; 4], "A / Enter · PLAY");
        }
    }
    browser.controls = controls;
    browser.selected = selected;
    browser.presented = Some((width, height, selected));
    ui.set(
        ui::native_ui::UiCanvasSlot::TheaterBrowser,
        Some(Arc::new(canvas)),
    );
}

impl Browser {
    pub fn show(&mut self) {
        self.open = true;
        self.entries.clear();
        self.task = None;
        self.error = None;
        self.page = 0;
        self.redraw = true;
        self.needs_scan = true;
        self.presented = None;
        self.selected = 0;
        self.controls.clear();
        self.previews.clear();
        self.preview_page = None;
    }

    pub(crate) fn navigate(
        &mut self,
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
                    self.actions.push(self.controls[index].action.clone());
                }
            }
            self.cursor = cursor;
        }
        if direction != Vec2::ZERO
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
            self.actions
                .push(self.controls[self.selected].action.clone());
        }
    }
}
