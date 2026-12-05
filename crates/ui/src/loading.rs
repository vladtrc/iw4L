use frame::window::WindowRuntime;
use gpu_core::colour::Rgba;
use render_scene::camera_state::{Camera, Camera2d, ClearColorConfig};
use render_scene::{NativeDevice, NativeQueue};
use std::time::Duration;

use async_task::Task;
use bevy_ecs::prelude::*;
use futures_lite::future;

use crate::native_ui::{
    NativeUi, NativeUiFont, TextureHandle,
    canvas::{Canvas, text_width},
};
use gpu_core::texture::{NativeTexture, TextureUpload};
use gpu_core::wgpu as rr;
use std::sync::Arc;

pub use asset_transport::LoadProgress;
pub use assets::{LoadingPreviewSource, LoadingScreen};

use crate::load_table::{RowState, format_elapsed, project, total_elapsed};

#[derive(Component)]
pub(crate) struct LoadingRoot;

#[derive(Component)]
pub(crate) struct LoadingOverlayTitle(String, u64);

#[derive(Component)]
pub(crate) struct LoadingCamera;

#[derive(Component)]
pub(crate) struct OverlayUiCamera;

fn spawn_overlay_ui_camera(commands: &mut Commands) {
    commands.spawn((
        Camera2d,
        Camera(render_scene::camera_state::CameraState {
            order: 200,

            clear_color: ClearColorConfig::Custom(Rgba::TRANSPARENT),
            ..Default::default()
        }),
        crate::UiCamera,
        OverlayUiCamera,
    ));
}

pub(crate) fn dismiss_loading_overlay(
    commands: &mut Commands,
    chrome: impl IntoIterator<Item = Entity>,
    overlay_cams: impl IntoIterator<Item = Entity>,
    spawn_console_camera: bool,
) {
    for entity in chrome {
        commands.entity(entity).try_despawn();
    }
    let mut overlay_n = 0usize;
    for entity in overlay_cams {
        overlay_n += 1;
        if !spawn_console_camera {
            commands.entity(entity).try_despawn();
        }
    }
    commands.remove_resource::<frame::FrameValue<LoadingScreen>>();
    commands.remove_resource::<frame::FrameValue<LoadingPreviewSource>>();
    if spawn_console_camera && overlay_n == 0 {
        spawn_overlay_ui_camera(commands);
    }
}

struct LoadingPreviewTask {
    identity: PreviewIdentity,
    task: Task<Option<(u32, u32, Vec<u8>)>>,
}

#[derive(Clone, PartialEq, Eq)]
struct PreviewIdentity {
    publication_id: u64,
    map_name: String,
}

impl PreviewIdentity {
    fn matches(&self, source: &LoadingPreviewSource) -> bool {
        self.map_name == source.map_name
    }
}

const LETTER_STEP: Duration = Duration::from_millis(140);
const LETTER_FONT_PX: f32 = 56.0;
const LETTER_FONT_MIN: f32 = 28.0;
const MODE_FONT_PX: f32 = 22.0;
const WORLD_FONT_PX: f32 = 26.0;
const STATUS_FONT_PX: f32 = 14.0;
const STATUS_NUMBER_COL_PX: f32 = 64.0;
const STATUS_NAME_GAP_PX: f32 = 28.0;
const STATUS_UNIT_COL_PX: f32 = 124.0;
/// Every row is the same height, whether it says anything or not.
const STATUS_ROW_PX: f32 = 20.0;
const STATUS_SLOTS: usize = 6;
/// The table is redrawn about ten times a second; the letters keep their own
/// per-frame animation.
const STATUS_TABLE_PERIOD: Duration = Duration::from_millis(100);
const LOADING_CLEAR: Rgba = Rgba::srgb(0.08, 0.09, 0.12);
const STATUS_TOTAL: Rgba = Rgba::srgb(0.92, 0.93, 0.95);
const STATUS_FAILED: Rgba = Rgba::srgb(1.0, 0.35, 0.25);

fn rgba(color: Rgba) -> [f32; 4] {
    color.srgb_array()
}

fn shadow(canvas: &mut Canvas, x: f32, y: f32, size: f32, color: Rgba, text: &str) {
    canvas.text([x + 1.5, y + 1.5], size, [0., 0., 0., 0.75], text);
    canvas.text([x, y], size, rgba(color), text);
}

#[derive(Default)]
struct LoadingCanvasState {
    preview: Option<TextureHandle>,
    slots: [Option<asset_transport::StageId>; STATUS_SLOTS],
    rows: Vec<(String, String, String, Rgba)>,
    next_refresh: Option<std::time::Instant>,
}

#[derive(Default)]
pub struct LoadingRuntime {
    canvas: LoadingCanvasState,
    task: Option<LoadingPreviewTask>,
}

impl LoadingRuntime {
    pub fn prepare(&mut self, world: &mut World) {
        if !world.contains_resource::<NativeUi>() {
            return;
        }
        let Some(screen) = world.get_resource::<frame::FrameValue<LoadingScreen>>() else {
            self.task = None;
            return;
        };
        let title = screen.title().to_owned();
        let mode = screen.mode_label().to_owned();
        let progress = screen.progress.clone();
        let publication = world
            .get_resource::<frame::FrameValue<assets::ActiveUiImages>>()
            .map(|publication| publication.0.clone());
        let publication_id = publication.as_ref().map_or(0, |p| p.id());
        let mut existing =
            world.query_filtered::<(Entity, Option<&LoadingOverlayTitle>), With<LoadingRoot>>();
        let mut cameras = world.query_filtered::<Entity, With<LoadingCamera>>();
        let mut overlays = world.query_filtered::<Entity, With<OverlayUiCamera>>();
        if existing.iter(world).any(|(_, owner)| {
            owner.is_some_and(|owner| owner.0 == title && owner.1 == publication_id)
        }) && overlays.iter(world).next().is_none()
        {
            return;
        }
        if existing.iter(world).next().is_none() {
            self.task = None;
        }
        let stale: Vec<_> = existing
            .iter(world)
            .map(|(entity, _)| entity)
            .chain(cameras.iter(world))
            .chain(overlays.iter(world))
            .collect();
        self.canvas = LoadingCanvasState::default();
        for entity in stale {
            world.despawn(entity);
        }
        world.spawn((
            Camera2d,
            Camera(render_scene::camera_state::CameraState {
                order: 100,
                clear_color: ClearColorConfig::Custom(LOADING_CLEAR),
                ..Default::default()
            }),
            crate::UiCamera,
            LoadingCamera,
        ));
        world.spawn((
            LoadingRoot,
            LoadingOverlayTitle(title.clone(), publication_id),
        ));
        diag::info!(
            Ui,
            "loading: screen spawned (title=`{}`, mode=`{}`)",
            title,
            mode
        );
        if let Some(source) = world.get_resource::<frame::FrameValue<LoadingPreviewSource>>()
            && let Some(publication) = publication
        {
            let same = self.task.as_ref().is_some_and(|task| {
                task.identity.matches(source) && task.identity.publication_id == publication.id()
            });
            if !same {
                self.task = Some(begin_loading_preview_decode(source, progress, publication));
            }
        }
    }

    pub fn update(&mut self, world: &mut World) {
        if !world.contains_resource::<NativeUi>() {
            return;
        }
        self.prepare(world);
        self.poll(world);
        self.draw(world);
    }
}

fn begin_loading_preview_decode(
    source: &LoadingPreviewSource,
    progress: LoadProgress,
    publication: asset_material::UiImagePublication,
) -> LoadingPreviewTask {
    let identity = PreviewIdentity {
        publication_id: publication.id(),
        map_name: source.map_name.clone(),
    };
    let worlds: Vec<(std::path::PathBuf, String)> =
        std::iter::once((source.path.clone(), source.map_name.clone()))
            .chain(source.more.iter().cloned())
            .collect();

    let task = assets::spawn_load(async move {
        let stage = progress.begin(asset_transport::StageId::Preview, None);
        let mut previews = Vec::with_capacity(worlds.len());
        for (zone_ff, map_name) in &worlds {
            match asset_material::decode_map_preview(&publication, zone_ff, map_name) {
                Ok(decoded) => previews.push(decoded),
                Err(error) => {
                    diag::warn!(Ui, "loading: preview index: {error}");
                    stage.fail();
                    return None;
                }
            }
        }
        let decoded = match previews.len() {
            1 => previews.pop().flatten(),
            _ => stack_previews(&previews),
        };
        // A zone with no loadscreen is not a failure — the branch simply had
        // nothing to decode.
        match decoded.is_some() {
            true => stage.done(),
            false => stage.skip(),
        }
        decoded
    });
    LoadingPreviewTask { identity, task }
}

/// A merged map's previews as equal horizontal bands, world 0 at the bottom:
/// each band shows the middle of its world's preview at the size of the
/// largest. A world with no preview leaves its band the loading color.
fn stack_previews(previews: &[Option<(u32, u32, Vec<u8>)>]) -> Option<(u32, u32, Vec<u8>)> {
    let width = previews.iter().flatten().map(|p| p.0).max()?;
    let height = previews.iter().flatten().map(|p| p.1).max()?;
    let bands = previews.len() as u32;
    let clear = LOADING_CLEAR.srgb_bytes();
    let mut pixels = clear.repeat((width * height) as usize);
    for y in 0..height {
        let band = (y * bands / height).min(bands - 1);
        let Some((sw, sh, source)) = &previews[(bands - 1 - band) as usize] else {
            continue;
        };
        // The band's row as a fraction of the band, mapped onto the source's
        // middle slice of the band's aspect.
        let band_top = band * height / bands;
        let band_rows = (band + 1) * height / bands - band_top;
        let slice = (f64::from(*sh) / f64::from(bands)).max(1.0);
        let slice_top = (f64::from(*sh) - slice) / 2.0;
        let along = (f64::from(y - band_top) + 0.5) / f64::from(band_rows.max(1));
        let sy = (slice_top + along * slice - 0.5).clamp(0.0, f64::from(sh - 1));
        for x in 0..width {
            let sx = ((f64::from(x) + 0.5) * f64::from(*sw) / f64::from(width) - 0.5)
                .clamp(0.0, f64::from(sw - 1));
            let to = ((y * width + x) * 4) as usize;
            pixels[to..to + 4].copy_from_slice(&bilinear(source, *sw, *sh, sx, sy));
        }
    }
    Some((width, height, pixels))
}

fn bilinear(pixels: &[u8], width: u32, height: u32, x: f64, y: f64) -> [u8; 4] {
    let (x0, y0) = (x.floor() as u32, y.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(width - 1), (y0 + 1).min(height - 1));
    let (fx, fy) = (x - f64::from(x0), y - f64::from(y0));
    let at = |x: u32, y: u32, c: usize| f64::from(pixels[((y * width + x) * 4) as usize + c]);
    std::array::from_fn(|c| {
        let top = at(x0, y0, c) * (1.0 - fx) + at(x1, y0, c) * fx;
        let bottom = at(x0, y1, c) * (1.0 - fx) + at(x1, y1, c) * fx;
        (top * (1.0 - fy) + bottom * fy).round() as u8
    })
}

impl LoadingRuntime {
    fn poll(&mut self, world: &mut World) {
        let Some(task) = self.task.as_mut() else {
            return;
        };
        let Some(decoded) = future::block_on(future::poll_once(&mut task.task)) else {
            return;
        };
        let identity = task.identity.clone();
        self.task = None;
        let Some(source) = world.get_resource::<frame::FrameValue<LoadingPreviewSource>>() else {
            return;
        };
        if !identity.matches(source)
            || world
                .get_resource::<frame::FrameValue<assets::ActiveUiImages>>()
                .is_none_or(|publication| publication.0.id() != identity.publication_id)
        {
            return;
        }
        if !world.contains_resource::<frame::FrameValue<LoadingScreen>>() {
            return;
        }
        let mut roots = world.query_filtered::<Entity, With<LoadingRoot>>();
        let root = roots.single(world);
        let device = world.get_resource::<NativeDevice>();
        let queue = world.get_resource::<NativeQueue>();
        match (decoded, root) {
            (Some((width, height, pixels)), Ok(_)) => {
                let (Some(device), Some(queue)) = (device, queue) else {
                    return;
                };
                if width == 0
                    || height == 0
                    || pixels.len() as u64 != u64::from(width) * u64::from(height) * 4
                {
                    return;
                }
                self.canvas.preview = Some(NativeTexture::upload(
                    device.wgpu_device(),
                    queue,
                    TextureUpload {
                        descriptor: rr::TextureDescriptor {
                            label: Some("loading preview"),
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
                        data: Some(pixels),
                        data_order: Default::default(),
                        view: None,
                        sampler: None,
                        retain_cpu: false,
                    },
                ));
                world
                    .resource_mut::<frame::FrameValue<LoadingScreen>>()
                    .mark_preview_ready();
                diag::info!(Ui, "loading: map preview ready ({width}x{height})");
            }
            (None, _) => {
                diag::info!(Ui, "loading: no map preview in IWD (keeping solid color)");
            }
            (_, Err(_)) => {}
        }
    }
}

impl LoadingCanvasState {
    fn refresh(&mut self, screen: &LoadingScreen, load: Option<&assets::MapLoadProcess>) {
        let now = std::time::Instant::now();
        if self.next_refresh.is_some_and(|due| now < due) {
            return;
        }
        self.next_refresh = Some(now + STATUS_TABLE_PERIOD);
        let snapshot = load
            .map(|p| &p.progress)
            .unwrap_or(&screen.progress)
            .snapshot();
        let table = project(&snapshot);
        for row in table.running.iter().chain(table.ended.iter()) {
            if self.slots.contains(&Some(row.id)) {
                continue;
            }
            let slot = self.slots.iter().position(Option::is_none).or_else(|| {
                self.slots.iter().position(|id| {
                    id.and_then(|id| table.row(id))
                        .is_some_and(|held| matches!(held.state, RowState::Done | RowState::Reused))
                })
            });
            if let Some(slot) = slot {
                self.slots[slot] = Some(row.id);
            }
        }
        let elapsed = format_elapsed(total_elapsed(&snapshot));
        let (name, paint) = match screen.failure() {
            Some(reason) => (format!("Map load failed — {reason}"), STATUS_FAILED),
            None => ("Loading".to_owned(), STATUS_TOTAL),
        };
        self.rows.clear();
        self.rows.push((name, elapsed.number, elapsed.unit, paint));
        for id in self.slots {
            self.rows.push(match id.and_then(|id| table.row(id)) {
                Some(row) => (
                    row.name.clone(),
                    row.value.number.clone(),
                    row.value.unit.clone(),
                    row.state.color(),
                ),
                None => (String::new(), String::new(), String::new(), STATUS_TOTAL),
            });
        }
    }
}

impl LoadingRuntime {
    fn draw(&mut self, world: &mut World) {
        let Some(mut screen) = world.get_resource_mut::<frame::FrameValue<LoadingScreen>>() else {
            world
                .resource_mut::<NativeUi>()
                .set(crate::native_ui::UiCanvasSlot::Loading, None);
            self.canvas = LoadingCanvasState::default();
            return;
        };
        screen.tick_elapsed();
        if screen.is_complete() {
            world
                .resource_mut::<NativeUi>()
                .set(crate::native_ui::UiCanvasSlot::Loading, None);
            self.canvas = LoadingCanvasState::default();
            self.task = None;
            let mut roots =
                world.query_filtered::<Entity, Or<(With<LoadingRoot>, With<LoadingCamera>)>>();
            let chrome: Vec<_> = roots.iter(world).collect();
            let mut commands = world.commands();
            dismiss_loading_overlay(&mut commands, chrome, std::iter::empty(), true);
            world.flush();
            diag::info!(Ui, "loading: screen dismissed");
            return;
        }
        let screen = world.resource::<frame::FrameValue<LoadingScreen>>();
        let load = world.get_resource::<frame::FrameValue<assets::LoadRuntime>>();
        self.canvas
            .refresh(screen, load.and_then(|state| state.process.as_ref()));
        let Some(window) = world
            .get_resource::<WindowRuntime>()
            .map(|runtime| &runtime.window)
        else {
            world
                .resource_mut::<NativeUi>()
                .set(crate::native_ui::UiCanvasSlot::Loading, None);
            return;
        };
        let font = world.resource::<NativeUiFont>();
        let (w, h) = (window.width(), window.height());
        let mut canvas = Canvas::new(w, h);
        canvas.rect([0., 0., w, h], rgba(LOADING_CLEAR));
        if let Some(preview) = self.canvas.preview.clone() {
            canvas.image([0., 0., w, h], [1.; 4], preview);
        }
        let left = w * 0.11;
        let right = w * 0.89;
        let bottom = h * 0.9;
        let letter_px = letter_font_px(screen.title());
        let mode_y = bottom - MODE_FONT_PX;
        shadow(
            &mut canvas,
            left,
            mode_y,
            MODE_FONT_PX,
            STATUS_TOTAL,
            screen.mode_label(),
        );
        let title_y = mode_y - letter_px - 8.;
        let active = ping_pong(
            (screen.elapsed().as_millis() / LETTER_STEP.as_millis()) as usize,
            screen.title().chars().count(),
        );
        let inactive = if screen.preview_ready() {
            Rgba::srgb(0.96, 0.96, 0.97)
        } else {
            Rgba::srgb(0.42, 0.44, 0.47)
        };
        let mut x = left;
        for (i, letter) in screen.title().chars().enumerate() {
            let letter = letter.to_string();
            let color = if i == active {
                Rgba::srgb(1., 0.62, 0.12)
            } else {
                inactive
            };
            shadow(&mut canvas, x, title_y, letter_px, color, &letter);
            x += text_width(&font.0, letter_px, &letter);
        }
        for (i, world) in screen.worlds().iter().enumerate() {
            let y = title_y - (i + 1) as f32 * (WORLD_FONT_PX + 8.);
            shadow(
                &mut canvas,
                left,
                y,
                WORLD_FONT_PX,
                Rgba::srgb(0.72, 0.74, 0.77),
                world,
            );
        }
        let unit_x = right - STATUS_UNIT_COL_PX;
        let name_end = unit_x - STATUS_NUMBER_COL_PX - STATUS_NAME_GAP_PX;
        let row_height = STATUS_ROW_PX + 2.;
        let top = bottom - (STATUS_SLOTS + 2) as f32 * row_height;
        for (i, (name, number, unit, color)) in self.canvas.rows.iter().enumerate() {
            let row = if i == 0 { 0 } else { i + 1 };
            let y = top + row as f32 * row_height;
            let name_left = w * 0.51;
            let mut name = name.clone();
            while !name.is_empty()
                && text_width(&font.0, STATUS_FONT_PX, &name) > (name_end - name_left).max(0.)
            {
                name.pop();
            }
            shadow(
                &mut canvas,
                name_end - text_width(&font.0, STATUS_FONT_PX, &name),
                y,
                STATUS_FONT_PX,
                *color,
                &name,
            );
            shadow(
                &mut canvas,
                unit_x - 8. - text_width(&font.0, STATUS_FONT_PX, number),
                y,
                STATUS_FONT_PX,
                *color,
                number,
            );
            shadow(&mut canvas, unit_x + 6., y, STATUS_FONT_PX, *color, unit);
        }
        world.resource_mut::<NativeUi>().set(
            crate::native_ui::UiCanvasSlot::Loading,
            Some(Arc::new(canvas)),
        );
    }
}

fn ping_pong(step: usize, count: usize) -> usize {
    if count <= 1 {
        return 0;
    }
    let period = 2 * (count - 1);
    let phase = step % period;
    if phase < count { phase } else { period - phase }
}

fn letter_font_px(title: &str) -> f32 {
    let n = title.chars().count().max(1) as f32;
    (LETTER_FONT_PX * 10.0 / n).clamp(LETTER_FONT_MIN, LETTER_FONT_PX)
}
