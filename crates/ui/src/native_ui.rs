//! Explicit canvas rendering, with a temporary frame storage adapter.
use render_scene::FrameViewTarget as ViewTarget;
use render_scene::camera_state::{Camera, RenderTarget};
use render_scene::{NativeDevice, NativeQueue};
use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::render_runtime::{
    NativeFrameLayer, NativeLayerFrame, NativeRenderEntity, NativeRenderRegistration,
};
use gpu_core::canvas::{Canvas, CanvasRenderer};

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

/// Frame layers are explicit owned draw lists. Publishing one layer cannot
/// erase another producer's overlay.
#[derive(Resource, Default)]
pub struct NativeUi {
    pub gap: Option<Arc<Canvas>>,
    pub loading: Option<Arc<Canvas>>,
    pub console: Option<Arc<Canvas>>,
    pub diagnostics: Option<Arc<Canvas>>,
    pub chat: Option<Arc<Canvas>>,
    pub video: Option<Arc<Canvas>>,
    pub theater: Option<Arc<Canvas>>,
    pub theater_browser: Option<Arc<Canvas>>,
    pub theater_seek: Option<Arc<Canvas>>,
}

#[derive(Default)]
struct ExtractedUi {
    target: Option<Entity>,
    layers: [Option<Arc<Canvas>>; 9],
}

fn extract_ui(main: &mut World, extracted: &mut ExtractedUi) {
    let mut cameras = main.query::<(Entity, &Camera, &NativeRenderEntity, Has<frame::UiCamera>)>();
    let source = main.resource::<NativeUi>();
    let layers = main.resource::<crate::UiLayers>();
    extracted.target = cameras
        .iter(main)
        .filter(|(_, camera, _, _)| {
            camera.is_active && matches!(camera.target, RenderTarget::Window)
        })
        .max_by_key(|(entity, camera, _, marked)| (*marked, camera.order, entity.to_bits()))
        .map(|(_, _, render, _)| render.id());
    use crate::UiLayer;
    let visible = |layer, canvas: &Option<Arc<Canvas>>| {
        if layers.is_visible(layer) {
            canvas.clone()
        } else {
            None
        }
    };
    extracted.layers = [
        visible(UiLayer::Hud, &source.chat),
        visible(UiLayer::Loading, &source.gap),
        visible(UiLayer::Loading, &source.loading),
        visible(UiLayer::Overlay, &source.theater_browser),
        visible(UiLayer::Overlay, &source.theater_seek),
        visible(UiLayer::Overlay, &source.theater),
        visible(UiLayer::Overlay, &source.video),
        visible(UiLayer::Overlay, &source.diagnostics),
        visible(UiLayer::Overlay, &source.console),
    ];
}

#[derive(Default)]
struct CanvasRenderState(Option<CanvasRenderer>);

fn render_ui(
    target: &ViewTarget,
    extracted: &ExtractedUi,
    device: &NativeDevice,
    queue: &NativeQueue,
    state: &mut CanvasRenderState,
) -> Option<gpu_core::wgpu::CommandEncoder> {
    if extracted.layers.iter().all(Option::is_none) {
        return None;
    }
    let format = target.main_texture_format();
    let device = device.wgpu_device();
    if state
        .0
        .as_ref()
        .is_none_or(|renderer| !renderer.belongs_to(device))
    {
        state.0 = Some(CanvasRenderer::new(
            device,
            queue,
            ab_glyph::FontArc::try_from_slice(FONT_BYTES).expect("bundled UI font"),
        ));
    }
    // Record all UI layers in one stream upload: later writes to the same
    // buffer must not replace vertices referenced by an earlier pass.
    let attachment = target.get_unsampled_color_attachment();
    let mut encoder = device.create_command_encoder(&gpu_core::wgpu::CommandEncoderDescriptor {
        label: Some("native UI pass"),
    });
    state.0.as_mut().expect("canvas ready").record_layers(
        queue,
        &mut encoder,
        attachment.view,
        format,
        extracted.layers.iter().flatten().map(Arc::as_ref),
    );
    Some(encoder)
}

#[derive(Default)]
struct NativeUiLayer {
    extracted: ExtractedUi,
    state: CanvasRenderState,
}
impl NativeFrameLayer for NativeUiLayer {
    fn transfer(&mut self, main: &mut World) {
        extract_ui(main, &mut self.extracted);
    }
    fn record(&mut self, frame: NativeLayerFrame<'_>) -> Option<gpu_core::wgpu::CommandEncoder> {
        if self.extracted.target != Some(frame.id) {
            return None;
        }
        render_ui(
            frame.target,
            &self.extracted,
            frame.device,
            frame.queue,
            &mut self.state,
        )
    }
}

pub(crate) fn register(app: &mut App) {
    app.init_resource::<NativeUi>()
        .init_resource::<NativeUiFont>();
    if let Some(render) = NativeRenderRegistration::get(app) {
        render.passes_mut().ui = Some(Box::new(NativeUiLayer::default()));
    }
}
