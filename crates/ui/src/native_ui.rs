//! Explicit canvas rendering on top of the native render layer.
use std::sync::Arc;

use frame::FrameState;
use render_frontend::scene::RenderSceneState;
use render_frontend::scene::camera_state::{Camera, RenderTarget};
use render_gpu::contracts::canvas_layer::{CanvasCommands, NativeCanvasLayer};
use render_gpu::contracts::layers::{NativeFrameLayer, NativeLayerFrame};
use render_gpu::contracts::native_camera::NativeViewId;
use render_gpu::resources::canvas::Canvas;

use crate::UiState;

pub use render_gpu::resources::canvas;
pub use render_gpu::resources::texture::{NativeTexture, TextureHandle, TextureUpload};

pub const FONT_BYTES: &[u8] = include_bytes!("../assets/OpenMono-Regular.ttf");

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
        Self::Chat,
        Self::Gap,
        Self::Loading,
        Self::TheaterBrowser,
        Self::TheaterSeek,
        Self::Theater,
        Self::Video,
        Self::Diagnostics,
        Self::Console,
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

#[derive(Default)]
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

pub struct NativeUiLayer(NativeCanvasLayer<9>);

impl NativeUiLayer {
    pub fn new(font: ab_glyph::FontArc) -> Self {
        Self(NativeCanvasLayer::new(font))
    }

    pub fn transfer(
        &mut self,
        frame: &FrameState,
        scene: &RenderSceneState,
        ui: &mut UiState,
        has_loading_screen: bool,
    ) {
        let mut best: Option<(bool, isize, u64, NativeViewId)> = None;
        let mut consider = |id: NativeViewId, camera: &Camera, marked: bool| {
            if camera.is_active && matches!(camera.target, RenderTarget::Window) {
                let key = (marked, camera.order, id.0, id);
                if best.is_none_or(|prev| (prev.0, prev.1, prev.2) < (key.0, key.1, key.2)) {
                    best = Some(key);
                }
            }
        };
        if let Some(cam) = scene.active_camera.get() {
            consider(render_frontend::scene::VIEW_ID_SCENE, &cam.camera, false);
        }
        for (id, slot) in scene.cameras.overlay_slots() {
            if let Some(slot) = slot {
                consider(id, &slot.camera, slot.ui_camera);
            }
        }
        let target = best.map(|(_, _, _, id)| id);
        let visible =
            crate::screen::layers_for_screen(frame.screen, frame.ui_draw.0, has_loading_screen);
        self.0.set_view(
            target,
            UiCanvasSlot::ALL.map(|slot| visible.contains(&slot.group())),
        );
        ui.native_ui.commands.transfer(&mut self.0);
    }
}

impl NativeFrameLayer for NativeUiLayer {
    fn record(
        &mut self,
        frame: NativeLayerFrame<'_>,
        encoder: &mut render_gpu::resources::wgpu::CommandEncoder,
    ) {
        self.0.record(frame, encoder);
    }
}
