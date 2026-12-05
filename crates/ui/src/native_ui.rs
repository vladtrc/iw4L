//! Explicit canvas rendering, with a temporary frame storage adapter.
use render_scene::camera_state::{Camera, RenderTarget};
use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::render_runtime::{
    NativeFrameLayer, NativeLayerFrame, NativeLayerTransfer, NativeRenderRegistration, native_view_id,
};
use gpu_core::canvas::Canvas;
use render_contracts::canvas_layer::{CanvasCommands, NativeCanvasLayer};

pub use gpu_core::canvas;
pub use gpu_core::texture::{NativeTexture, TextureHandle, TextureUpload};

pub const FONT_BYTES: &[u8] = include_bytes!("../assets/OpenMono-Regular.ttf");

#[derive(Resource)]
pub struct NativeUiFont(pub ab_glyph::FontArc);

impl Default for NativeUiFont {
    fn default() -> Self {
        Self(ab_glyph::FontArc::try_from_slice(FONT_BYTES).expect("bundled UI font"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum UiCanvasSlot {
    Chat,
    Gap,
    Loading,
    TheaterBrowser,
    TheaterSeek,
    Theater,
    Video,
    Diagnostics,
    Console,
}

impl UiCanvasSlot {
    const ALL: [Self; 9] = [
        Self::Chat, Self::Gap, Self::Loading, Self::TheaterBrowser, Self::TheaterSeek,
        Self::Theater, Self::Video, Self::Diagnostics, Self::Console,
    ];

    fn group(self) -> crate::UiLayer {
        use crate::UiLayer;
        match self {
            Self::Chat => UiLayer::Hud,
            Self::Gap | Self::Loading => UiLayer::Loading,
            _ => UiLayer::Overlay,
        }
    }
}

#[derive(Resource, Default)]
pub struct NativeUi {
    commands: CanvasCommands<9>,
}

impl NativeUi {
    pub fn set(&mut self, slot: UiCanvasSlot, canvas: Option<Arc<Canvas>>) {
        self.commands.set(slot as usize, canvas);
    }

    pub fn get(&self, slot: UiCanvasSlot) -> Option<Arc<Canvas>> {
        self.commands.get(slot as usize)
    }
}

struct NativeUiLayer(NativeCanvasLayer<9>);

impl NativeLayerTransfer for NativeUiLayer {
    fn transfer(&mut self, main: &mut World) {
        let mut cameras = main.query::<(Entity, &Camera, Has<frame::UiCamera>)>();
        let target = cameras
            .iter(main)
            .filter_map(|(entity, camera, marked)| {
                let render = native_view_id(entity);
                (camera.is_active && matches!(camera.target, RenderTarget::Window))
                    .then_some((entity, camera, marked, render))
            })
            .max_by_key(|(entity, camera, marked, _)| (*marked, camera.order, entity.to_bits()))
            .map(|(_, _, _, render)| render);
        let screen = main.get_resource::<frame::AppScreen>().copied().unwrap_or(frame::AppScreen::MainMenu);
        let ui_draw = main.get_resource::<frame::UiDraw>().copied().unwrap_or_default().0;
        let visible = crate::screen::layers_for_screen(screen, ui_draw, main.contains_resource::<frame::FrameValue<assets::LoadingScreen>>());
        self.0.set_view(target, UiCanvasSlot::ALL.map(|slot| visible.contains(&slot.group())));
        main.resource_mut::<NativeUi>().commands.transfer(&mut self.0);
    }
}

impl NativeFrameLayer for NativeUiLayer {
    fn record(&mut self, frame: NativeLayerFrame<'_>) -> Option<gpu_core::wgpu::CommandEncoder> {
        self.0.record(frame)
    }
}

pub(crate) fn register(app: &mut App) {
    app.init_resource::<NativeUi>()
        .init_resource::<NativeUiFont>();
    let font = app.world().resource::<NativeUiFont>().0.clone();
    if let Some(render) = NativeRenderRegistration::get(app.world_mut()) {
        render.set_ui_layer(NativeUiLayer(NativeCanvasLayer::new(font)));
    }
}
