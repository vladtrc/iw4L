use std::sync::{Arc, Weak};

use ab_glyph::FontArc;
use crate::resources::{
    canvas::{Canvas, CanvasRenderer},
    wgpu,
};

use crate::contracts::{
    NativeViewId,
    layers::{NativeFrameLayer, NativeLayerFrame},
};

pub struct CanvasCommands<const N: usize> {
    pending: [Option<Option<Arc<Canvas>>>; N],
    published: [Weak<Canvas>; N],
}

impl<const N: usize> Default for CanvasCommands<N> {
    fn default() -> Self {
        Self {
            pending: std::array::from_fn(|_| None),
            published: std::array::from_fn(|_| Weak::new()),
        }
    }
}

impl<const N: usize> CanvasCommands<N> {
    pub fn set(&mut self, index: usize, canvas: Option<Arc<Canvas>>) {
        self.pending[index] = Some(canvas);
    }

    pub fn get(&self, index: usize) -> Option<Arc<Canvas>> {
        match &self.pending[index] {
            Some(canvas) => canvas.clone(),
            None => self.published[index].upgrade(),
        }
    }

    pub fn transfer(&mut self, layer: &mut NativeCanvasLayer<N>) {
        for index in 0..N {
            if let Some(canvas) = self.pending[index].take() {
                layer.canvases[index] = canvas;
                self.published[index] = layer.canvases[index]
                    .as_ref()
                    .map_or_else(Weak::new, Arc::downgrade);
            }
        }
    }
}

pub struct NativeCanvasLayer<const N: usize> {
    target: Option<NativeViewId>,
    canvases: [Option<Arc<Canvas>>; N],
    visible: [bool; N],
    font: FontArc,
    renderer: Option<CanvasRenderer>,
}

impl<const N: usize> NativeCanvasLayer<N> {
    pub fn new(font: FontArc) -> Self {
        Self {
            target: None,
            canvases: std::array::from_fn(|_| None),
            visible: [false; N],
            font,
            renderer: None,
        }
    }

    pub fn set_view(&mut self, target: Option<NativeViewId>, visible: [bool; N]) {
        self.target = target;
        self.visible = visible;
    }
}

impl<const N: usize> NativeFrameLayer for NativeCanvasLayer<N> {
    fn record(&mut self, frame: NativeLayerFrame<'_>) -> Option<wgpu::CommandEncoder> {
        if self.target != Some(frame.id)
            || !self
                .canvases
                .iter()
                .zip(self.visible)
                .any(|(canvas, visible)| visible && canvas.is_some())
        {
            return None;
        }
        let device = frame.device.wgpu_device();
        if self
            .renderer
            .as_ref()
            .is_none_or(|renderer| !renderer.belongs_to(device))
        {
            self.renderer = Some(CanvasRenderer::new(device, frame.queue, self.font.clone()));
        }
        // One stream upload: later writes must not replace vertices referenced by an earlier pass.
        let attachment = frame.target.get_unsampled_color_attachment();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("native UI pass"),
        });
        self.renderer
            .as_mut()
            .expect("canvas renderer")
            .record_layers(
                frame.queue,
                &mut encoder,
                attachment.view,
                frame.target.main_texture_format(),
                self.canvases
                    .iter()
                    .zip(self.visible)
                    .filter_map(
                        |(canvas, visible)| {
                            if visible { canvas.as_deref() } else { None }
                        },
                    ),
            );
        Some(encoder)
    }
}
