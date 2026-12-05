//! Capture requests and asynchronous readback independent of a component store.
use crate::{camera_state::NormalizedRenderTarget, native_outputs::FrameOutputs};
use gpu_core::{
    commands::CommandBatch,
    present::{PresentBlitter, PresentKey, SourceColour},
    readback::{RgbaFrame, RgbaReadback},
    surface::OutputAttachment,
    wgpu,
};
use runtime_contracts::window::NativeWindowId;
use std::sync::{Arc, Mutex};

pub type CaptureResult = Result<RgbaFrame, String>;
pub type CaptureCallback = Box<dyn FnOnce(CaptureResult) + Send + Sync + 'static>;

struct Request<Id> {
    id: Id,
    callback: CaptureCallback,
}

pub struct CaptureRequests<Id>(Arc<Mutex<Vec<Request<Id>>>>);
impl<Id> Clone for CaptureRequests<Id> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<Id> Default for CaptureRequests<Id> {
    fn default() -> Self {
        Self(Default::default())
    }
}
impl<Id> CaptureRequests<Id> {
    pub fn enqueue(&self, id: Id, callback: CaptureCallback) {
        self.0
            .lock()
            .expect("capture requests")
            .push(Request { id, callback });
    }
    pub fn transfer(&self, state: &mut CaptureState<Id>) {
        state
            .waiting
            .append(&mut self.0.lock().expect("capture requests"));
    }
}

pub struct CaptureCompletions<Id>(Arc<Mutex<Vec<(Request<Id>, CaptureResult)>>>);
impl<Id> Clone for CaptureCompletions<Id> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
impl<Id> Default for CaptureCompletions<Id> {
    fn default() -> Self {
        Self(Default::default())
    }
}
impl<Id> CaptureCompletions<Id> {
    pub fn deliver(&self) -> Vec<Id> {
        let completed = std::mem::take(&mut *self.0.lock().expect("capture completion queue"));
        completed
            .into_iter()
            .map(|(request, result)| {
                (request.callback)(result);
                request.id
            })
            .collect()
    }
}

struct CaptureTarget {
    key: NormalizedRenderTarget,
    real: OutputAttachment,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

pub struct CaptureState<Id> {
    waiting: Vec<Request<Id>>,
    target: Option<CaptureTarget>,
    readback: Option<(RgbaReadback, Vec<Request<Id>>)>,
    blitter: Option<PresentBlitter>,
}

impl<Id> Default for CaptureState<Id> {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
            target: None,
            readback: None,
            blitter: None,
        }
    }
}
impl<Id> CaptureState<Id> {
    pub fn enqueue(&mut self, id: Id, callback: CaptureCallback) {
        self.waiting.push(Request { id, callback });
    }
}

pub fn prepare_capture<Id>(
    outputs: &mut FrameOutputs,
    window: Option<(NativeWindowId, [u32; 2])>,
    device: &wgpu::Device,
    state: &mut CaptureState<Id>,
) {
    if state.waiting.is_empty() {
        return;
    }
    let Some((entity, size)) = window else {
        return;
    };
    let Some(key) = outputs
        .keys()
        .find(|key| matches!(key, NormalizedRenderTarget::Window(window) if *window == entity))
        .cloned()
    else {
        return;
    };
    let real = outputs.get(&key).expect("capture output").clone();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native screenshot output"),
        size: wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&Default::default());
    outputs.insert(
        key.clone(),
        OutputAttachment::new(view.clone(), texture.format()),
    );
    state.target = Some(CaptureTarget {
        key,
        real,
        texture,
        view,
    });
}

pub fn finish_capture<Id>(
    state: &mut CaptureState<Id>,
    outputs: &FrameOutputs,
    device: &wgpu::Device,
    pending: &mut CommandBatch,
    completed: &CaptureCompletions<Id>,
) {
    let Some(target) = state.target.take() else {
        return;
    };
    if !outputs
        .get(&target.key)
        .is_some_and(OutputAttachment::needs_present)
    {
        return;
    }
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("native capture copy and present"),
    });
    if state
        .blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        state.blitter = Some(PresentBlitter::new(device));
    }
    state.blitter.as_mut().expect("capture blitter").record(
        &mut encoder,
        &target.view,
        target.real.get_attachment(None),
        PresentKey {
            format: target.real.view_format,
            blend: None,
            source: SourceColour::Linear,
        },
        None,
    );
    let requests = std::mem::take(&mut state.waiting);
    match RgbaReadback::record(device, &mut encoder, &target.texture) {
        Ok(readback) => state.readback = Some((readback, requests)),
        Err(error) => completed
            .0
            .lock()
            .expect("capture completion queue")
            .extend(
                requests
                    .into_iter()
                    .map(|request| (request, Err(error.to_owned()))),
            ),
    }
    pending.push_encoder(encoder);
}

pub fn resolve_capture<Id: Send + 'static>(
    state: &mut CaptureState<Id>,
    completed: &CaptureCompletions<Id>,
) {
    let Some((readback, requests)) = state.readback.take() else {
        return;
    };
    let completed = completed.clone();
    readback.resolve(move |result| {
        let result = result.map_err(|error| error.to_string());
        let mut queue = completed.0.lock().expect("capture completion queue");
        let mut requests = requests.into_iter().peekable();
        while let Some(request) = requests.next() {
            if requests.peek().is_none() {
                queue.push((request, result));
                break;
            }
            queue.push((request, result.clone()));
        }
    });
}
