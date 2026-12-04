use crate::native_outputs::{FrameOutputs, prepare_native_outputs};
use crate::native_window_frame::NativeWindowFrame;
use bevy::prelude::*;
use frame::render_runtime::{
    Extract, ExtractSchedule, NativeRender, NativeRenderApp, NativeRenderStage,
};
use gpu_core::{
    present::{PresentBlitter, PresentKey, SourceColour},
    readback::RgbaReadback,
    surface::OutputAttachment,
    wgpu,
};
use render_scene::NativeCommands;
use render_scene::NativeDevice;
use render_scene::camera_state::NormalizedRenderTarget;
use std::sync::{Arc, Mutex};

pub use gpu_core::readback::RgbaFrame;
type CaptureResult = Result<RgbaFrame, String>;
type Callback = Box<dyn FnOnce(CaptureResult) + Send + Sync + 'static>;

#[derive(Component)]
pub struct NativeCaptureRequest(Mutex<Option<Callback>>);

impl NativeCaptureRequest {
    pub fn new(callback: impl FnOnce(CaptureResult) + Send + Sync + 'static) -> Self {
        Self(Mutex::new(Some(Box::new(callback))))
    }
}

struct Request {
    entity: Entity,
    callback: Callback,
}

#[derive(Clone, Default, Resource)]
struct Completed(Arc<Mutex<Vec<(Request, CaptureResult)>>>);

struct CaptureTarget {
    key: NormalizedRenderTarget,
    real: OutputAttachment,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[derive(Resource, Default)]
struct CaptureState {
    waiting: Vec<Request>,
    target: Option<CaptureTarget>,
    readback: Option<(RgbaReadback, Vec<Request>)>,
    blitter: Option<PresentBlitter>,
}

pub fn register(app: &mut App) {
    if app.get_sub_app(NativeRenderApp).is_none() {
        return;
    }
    let completed = Completed::default();
    app.insert_resource(completed.clone())
        .add_systems(First, deliver_captures);
    app.get_sub_app_mut(NativeRenderApp)
        .expect("render adapter")
        .insert_resource(completed)
        .init_resource::<CaptureState>()
        .add_systems(ExtractSchedule, extract_captures)
        .add_systems(
            NativeRender,
            prepare_capture
                .in_set(NativeRenderStage::PrepareViews)
                .after(prepare_native_outputs)
                .before(crate::native_view_alloc::prepare_native_view_targets),
        );
}

fn deliver_captures(mut commands: Commands, completed: Res<Completed>) {
    let completed = std::mem::take(&mut *completed.0.lock().expect("capture completion queue"));
    for (request, result) in completed {
        (request.callback)(result);
        commands.entity(request.entity).try_despawn();
    }
}

fn extract_captures(
    requests: Extract<Query<(Entity, &NativeCaptureRequest)>>,
    mut state: ResMut<CaptureState>,
) {
    for (entity, request) in &requests {
        if let Some(callback) = request.0.lock().expect("capture request").take() {
            state.waiting.push(Request { entity, callback });
        }
    }
}

fn prepare_capture(
    mut outputs: ResMut<FrameOutputs>,
    window: Res<NativeWindowFrame>,
    device: Res<NativeDevice>,
    mut state: ResMut<CaptureState>,
) {
    if state.waiting.is_empty() {
        return;
    }
    let Some(window) = window.0.as_ref() else {
        return;
    };
    let entity = window.entity;
    let Some(key) = outputs
        .keys()
        .find(|key| matches!(key, NormalizedRenderTarget::Window(window) if *window == entity))
        .cloned()
    else {
        return;
    };
    let real = outputs.get(&key).expect("capture output").clone();
    let texture = device
        .wgpu_device()
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("native screenshot output"),
            size: wgpu::Extent3d {
                width: window.settings.width,
                height: window.settings.height,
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

fn finish_capture(
    mut state: ResMut<CaptureState>,
    outputs: Res<FrameOutputs>,
    device: Res<NativeDevice>,
    mut pending: ResMut<NativeCommands>,
    completed: Res<Completed>,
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
    let device = device.wgpu_device();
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
    pending.0.push_encoder(encoder);
}

fn resolve_capture(mut state: ResMut<CaptureState>, completed: Res<Completed>) {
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

pub(crate) fn record(world: &mut World) {
    world
        .run_system_cached(finish_capture)
        .expect("record native capture");
}

pub(crate) fn resolve(world: &mut World) {
    world
        .run_system_cached(resolve_capture)
        .expect("resolve native capture");
}
