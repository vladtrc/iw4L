use crate::native_view::NativeFrameState;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::render_runtime::NativeRenderRegistration;
use render_contracts::capture::{
    CaptureCallback, CaptureCompletions, CaptureResult, finish_capture, prepare_capture,
    resolve_capture,
};
use render_scene::NativeDevice;
use std::sync::Mutex;

pub use gpu_core::readback::RgbaFrame;

#[derive(Component)]
pub struct NativeCaptureRequest(Mutex<Option<CaptureCallback>>);

impl NativeCaptureRequest {
    pub fn new(callback: impl FnOnce(CaptureResult) + Send + Sync + 'static) -> Self {
        Self(Mutex::new(Some(Box::new(callback))))
    }
}

#[derive(Clone, Default, Resource)]
struct Completed(CaptureCompletions<Entity>);

pub fn register(app: &mut App) {
    if !NativeRenderRegistration::exists(app) {
        return;
    }
    let completed = Completed::default();
    app.insert_resource(completed.clone())
        .add_systems(First, deliver_captures);
    NativeRenderRegistration::get(app)
        .expect("render adapter")
        .insert_resource(completed);
}

fn deliver_captures(mut commands: Commands, completed: Res<Completed>) {
    for entity in completed.0.deliver() {
        commands.entity(entity).try_despawn();
    }
}

pub(crate) fn extract_captures(main: &mut World, frame: &mut NativeFrameState) {
    let state = &mut frame.capture;
    let mut requests = main.query::<(Entity, &NativeCaptureRequest)>();
    for (entity, request) in requests.iter(main) {
        if let Some(callback) = request.0.lock().expect("capture request").take() {
            state.enqueue(entity, callback);
        }
    }
}

// Temporary storage boundary: the capture implementation itself receives
// explicit references and does not register or execute systems.
pub(crate) fn record(world: &World, frame: &mut NativeFrameState) {
    finish_capture(
        &mut frame.capture,
        &frame.outputs,
        world.resource::<NativeDevice>().wgpu_device(),
        &mut frame.commands.0,
        &world.resource::<Completed>().0,
    );
}

pub(crate) fn resolve(world: &World, frame: &mut NativeFrameState) {
    resolve_capture(&mut frame.capture, &world.resource::<Completed>().0);
}

pub(crate) fn prepare_frame(world: &World, frame: &mut NativeFrameState) {
    prepare_capture(
        &mut frame.outputs,
        frame
            .window
            .0
            .as_ref()
            .map(|window| (window.id, [window.settings.width, window.settings.height])),
        world.resource::<NativeDevice>().wgpu_device(),
        &mut frame.capture,
    );
}
