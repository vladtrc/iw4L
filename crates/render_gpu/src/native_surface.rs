use crate::native_window_frame::NativeWindowFrame;
use bevy::prelude::*;
use frame::render_runtime::Extract;
use gpu_core::{
    surface::{AcquireFailure, SurfaceFrame, SurfaceSession},
    wgpu,
};
use render_scene::camera_state::{CameraOutputMode, NormalizedRenderTarget};
use render_scene::{NativeAdapter, NativeDevice, NativeQueue, NativeSortedCameras};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

type SurfaceFactory = dyn Fn() -> Result<wgpu::Surface<'static>, String> + Send + Sync;

struct SurfaceProvision {
    create: Box<SurfaceFactory>,
    pending: Mutex<Option<wgpu::Surface<'static>>>,
    recreate: AtomicBool,
}

#[derive(Clone, Resource)]
pub struct NativeSurfaceSource {
    pub entity: Entity,
    provision: Arc<SurfaceProvision>,
}

impl NativeSurfaceSource {
    /// Must be called on the native window's owning thread.
    pub fn new(
        entity: Entity,
        create: impl Fn() -> Result<wgpu::Surface<'static>, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let initial = create()?;
        Ok(Self {
            entity,
            provision: Arc::new(SurfaceProvision {
                create: Box::new(create),
                pending: Mutex::new(Some(initial)),
                recreate: AtomicBool::new(false),
            }),
        })
    }
}

pub fn extract_surface_source(
    source: Extract<Option<Res<NativeSurfaceSource>>>,
    mut commands: Commands,
    #[cfg(any(target_os = "macos", target_os = "ios"))] _marker: bevy::ecs::system::NonSendMarker,
) {
    if let Some(source) = source.as_ref() {
        if source.provision.recreate.swap(false, Ordering::AcqRel) {
            match (source.provision.create)() {
                Ok(surface) => {
                    *source
                        .provision
                        .pending
                        .lock()
                        .expect("native surface handoff") = Some(surface);
                }
                Err(error) => {
                    diag::error!(World, "native surface recreation: {error}");
                    source.provision.recreate.store(true, Ordering::Release);
                }
            }
        }
        commands.insert_resource(NativeSurfaceSource::clone(source));
    } else {
        commands.remove_resource::<NativeSurfaceSource>();
    }
}

#[derive(Default, Resource)]
pub struct NativeSurfaceState {
    pub(crate) frame: Option<(Entity, SurfaceFrame)>,
    pub(crate) ready_to_present: bool,
    owner: Option<(Arc<SurfaceProvision>, SurfaceSession)>,
}

pub fn prepare_native_surface(
    source: Option<Res<NativeSurfaceSource>>,
    mut state: ResMut<NativeSurfaceState>,
    window: Res<NativeWindowFrame>,
    adapter: Res<NativeAdapter>,
    device: Res<NativeDevice>,
    cameras: Res<NativeSortedCameras>,
) {
    state.frame = None;
    state.ready_to_present = false;
    let Some(source) = source else {
        state.owner = None;
        return;
    };
    let Some(window) = window
        .0
        .as_ref()
        .filter(|window| window.entity == source.entity)
    else {
        state.owner = None;
        return;
    };
    let entity = window.entity;
    let targeted = cameras.0.iter().any(|camera| {
        matches!(&camera.target, Some(NormalizedRenderTarget::Window(window)) if *window == entity)
            && matches!(camera.output_mode, CameraOutputMode::Write { .. })
    });
    if !targeted && !window.initial_present {
        return;
    }
    // Output attachments have already been released at this point. A frame
    // that was not presented must be discarded before reconfiguration.
    if state
        .owner
        .as_ref()
        .is_none_or(|(provision, _)| !Arc::ptr_eq(provision, &source.provision))
    {
        let surface = source
            .provision
            .pending
            .lock()
            .expect("native surface handoff")
            .take();
        let Some(surface) = surface else {
            source.provision.recreate.store(true, Ordering::Release);
            return;
        };
        state.owner = Some((source.provision.clone(), SurfaceSession::new(surface)));
    }
    let surface = &mut state.owner.as_mut().expect("native surface").1;
    let settings = window.settings;
    let configure = |surface: &mut SurfaceSession| match surface.configure(
        &adapter,
        device.wgpu_device(),
        settings,
    ) {
        Ok(configured) => configured,
        Err(error) => {
            diag::error!(World, "native surface configuration: {error}");
            false
        }
    };
    if !configure(surface) {
        return;
    }
    let mut frame = surface.acquire();
    if matches!(frame, Err(AcquireFailure::Outdated)) && configure(surface) {
        frame = surface.acquire();
    }
    match frame {
        Ok(frame) => {
            state.frame = Some((entity, frame));
        }
        Err(AcquireFailure::Lost) => {
            state.owner = None;
            source.provision.recreate.store(true, Ordering::Release);
        }
        Err(AcquireFailure::Timeout | AcquireFailure::Occluded | AcquireFailure::Outdated) => {}
        Err(AcquireFailure::Validation) => diag::error!(World, "native surface validation error"),
    }
}

/// Number of acquired frames actually passed to the native queue for presentation.
#[derive(Default, Resource)]
pub struct NativePresentedFrames(pub u64);

pub fn render_native_frame(world: &mut World) {
    crate::native_view::render_native_graph(world);
    let (frame, ready) = {
        let mut state = world.resource_mut::<NativeSurfaceState>();
        (
            state.frame.take(),
            std::mem::take(&mut state.ready_to_present),
        )
    };
    if let Some((entity, frame)) = frame
        && ready
    {
        frame.present(world.resource::<NativeQueue>());
        world.resource_mut::<NativePresentedFrames>().0 += 1;
        if let Some(window) = world.resource_mut::<NativeWindowFrame>().0.as_mut()
            && window.entity == entity
        {
            window.initial_present = false;
        }
    }
    let _ = world
        .resource::<NativeDevice>()
        .wgpu_device()
        .poll(wgpu::PollType::Poll);
}
