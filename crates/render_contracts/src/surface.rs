//! Native window surface provisioning and presentation ownership.
use crate::window_frame::NativeWindowFrame;
use gpu_core::{
    surface::{AcquireFailure, SurfaceFrame, SurfaceSession},
    wgpu,
};
use runtime_contracts::window::NativeWindowId;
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

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone)]
pub struct NativeSurfaceSource {
    pub id: NativeWindowId,
    provision: Arc<SurfaceProvision>,
}

impl NativeSurfaceSource {
    /// Must be called on the native window's owning thread.
    pub fn new(
        id: NativeWindowId,
        create: impl Fn() -> Result<wgpu::Surface<'static>, String> + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let initial = create()?;
        Ok(Self {
            id,
            provision: Arc::new(SurfaceProvision {
                create: Box::new(create),
                pending: Mutex::new(Some(initial)),
                recreate: AtomicBool::new(false),
            }),
        })
    }
}

impl NativeSurfaceSource {
    /// Refresh a lost surface on its owning window thread, if requested.
    pub fn refresh(&self) -> Result<(), String> {
        if !self.provision.recreate.swap(false, Ordering::AcqRel) {
            return Ok(());
        }
        match (self.provision.create)() {
            Ok(surface) => {
                *self
                    .provision
                    .pending
                    .lock()
                    .expect("native surface handoff") = Some(surface);
                Ok(())
            }
            Err(error) => {
                self.provision.recreate.store(true, Ordering::Release);
                Err(error)
            }
        }
    }
}

#[derive(Default)]
pub struct NativeSurfaceState {
    pub frame: Option<(NativeWindowId, SurfaceFrame)>,
    pub ready_to_present: bool,
    owner: Option<(Arc<SurfaceProvision>, SurfaceSession)>,
}

pub fn prepare_native_surface(
    source: Option<&NativeSurfaceSource>,
    state: &mut NativeSurfaceState,
    window: &NativeWindowFrame,
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    targeted: bool,
) -> Result<(), String> {
    state.frame = None;
    state.ready_to_present = false;
    let Some(source) = source else {
        state.owner = None;
        return Ok(());
    };
    let Some(window) = window.0.as_ref().filter(|window| window.id == source.id) else {
        state.owner = None;
        return Ok(());
    };
    let entity = window.id;
    if !targeted && !window.initial_present {
        return Ok(());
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
            return Ok(());
        };
        state.owner = Some((source.provision.clone(), SurfaceSession::new(surface)));
    }
    let surface = &mut state.owner.as_mut().expect("native surface").1;
    let settings = window.settings;
    if !surface
        .configure(adapter, device, settings)
        .map_err(|e| format!("native surface configuration: {e}"))?
    {
        return Ok(());
    }
    let mut frame = surface.acquire();
    if matches!(frame, Err(AcquireFailure::Outdated))
        && surface
            .configure(adapter, device, settings)
            .map_err(|e| format!("native surface configuration: {e}"))?
    {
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
        Err(AcquireFailure::Validation) => return Err("native surface validation error".into()),
    }
    Ok(())
}

impl NativeSurfaceState {
    pub fn present(&mut self, window: &mut NativeWindowFrame, queue: &wgpu::Queue) -> bool {
        let frame = self.frame.take();
        let ready = std::mem::take(&mut self.ready_to_present);
        let Some((id, frame)) = frame.filter(|_| ready) else {
            return false;
        };
        frame.present(queue);
        if let Some(window) = window.0.as_mut().filter(|window| window.id == id) {
            window.initial_present = false;
        }
        true
    }
}
