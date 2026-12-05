mod native_camera_extract;
mod native_window_frame;

use bevy_ecs::prelude::*;
use frame::render_runtime::{
    NativeFrameDriver, NativeFrameExecution, NativeRenderRegistration, ScopeBoundaries,
};
use render_contracts::{
    capture::CaptureCompletions, device::NativeGpuHandles, layers::NativeFrameLayers,
};
use render_gpu::{NativeRenderShared, NativeRenderer, NativeScenePasses};
use render_scene::{
    NativeMsaa, NativeTextureViews,
    camera_state::{Camera, ClearColor},
};

#[derive(Resource, Clone, Debug, Default)]
pub struct RenderValue<T: Send + Sync + 'static> {
    value: T,
}

impl<T: Send + Sync + 'static> RenderValue<T> {
    pub fn new(value: T) -> Self {
        Self { value }
    }
    pub fn value(&self) -> &T {
        &self.value
    }
}

impl<T: Send + Sync + 'static> std::ops::Deref for RenderValue<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T: Send + Sync + 'static> std::ops::DerefMut for RenderValue<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

pub type NativeSurfaceSource = RenderValue<render_gpu::NativeSurfaceSource>;
pub type NativeTimingResults = RenderValue<render_gpu::NativeTimingResults>;
pub type NativeCaptureRequests = RenderValue<render_gpu::NativeCaptureRequests>;
pub type NativePresentedFrames = RenderValue<render_gpu::NativePresentedFrames>;
pub type ColourWorkingSet = RenderValue<render_gpu::ColourWorkingSet>;
pub(crate) type SamplerTable = RenderValue<render_gpu::SamplerTable>;
pub(crate) type PublishedRenderFrame = RenderValue<render_gpu::PublishedRenderFrame>;

#[derive(Resource, Default)]
pub struct NativeCaptureDelivery(CaptureCompletions<Option<u64>>);

impl NativeCaptureDelivery {
    pub fn take(world: &mut World) -> Self {
        world.remove_resource::<Self>().unwrap_or_default()
    }

    pub fn deliver(&self, world: &mut World) {
        for id in self.0.deliver().into_iter().flatten() {
            if let Some(entity) = Entity::try_from_bits(id) {
                let _ = world.despawn(entity);
            }
        }
    }
}

#[derive(Default)]
struct RenderTransfer {
    renderer: NativeRenderer,
    transfer_products: Option<fn(&mut World, &mut NativeRenderShared)>,
}

impl NativeFrameExecution for RenderTransfer {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }

    fn initialize(&mut self, gpu: NativeGpuHandles) {
        self.renderer.initialize_gpu(gpu);
    }

    fn transfer(
        &mut self,
        main: &mut World,
        driver: NativeFrameDriver,
        boundaries: ScopeBoundaries,
        layers: &mut NativeFrameLayers,
    ) {
        use render_gpu::diag::render_frame_diag::{begin_transfer, finish_transfer};
        let stages = self.renderer.shared_mut().stages.clone();
        begin_transfer(stages.as_ref());
        let started = std::time::Instant::now();
        if self.renderer.drawsurf_enabled() {
            self.renderer.apply_scope_boundaries(boundaries);
            self.renderer
                .transfer_hud(main.resource::<hud::HudTessGpuFrame>());
        }
        {
            let state = self.renderer.frame_mut();
            state.clear =
                render_contracts::camera_state::ClearColor(main.resource::<ClearColor>().0);
            state.manual_views = main.resource::<NativeTextureViews>().0.clone();
            state.source = main
                .get_resource::<NativeSurfaceSource>()
                .map(|source| source.value().clone());
            if let Some(source) = state.source.as_ref() {
                if let Err(error) = source.refresh() {
                    diag::error!(World, "native surface recreation: {error}");
                }
            }
            native_window_frame::extract_native_window(main, state);
            native_camera_extract::extract_native_cameras(main, &mut state.views);
        }
        self.renderer.transfer_pending_captures();
        if let Some(mut writes) =
            main.get_resource_mut::<render_scene::ModelLightingAtlasTileWrites>()
        {
            self.renderer.transfer_tiles(&mut writes);
        }
        if let Some(transfer) = driver.transfer_world {
            let ready = transfer(main, self.renderer.gpu_device());
            self.renderer.set_world_ready(ready);
        }
        if let Some(transfer) = self.transfer_products {
            transfer(main, self.renderer.shared_mut());
        }
        driver.transfer_layers(main, layers);
        finish_transfer(stages.as_ref(), started.elapsed().as_secs_f32() * 1000.0);
    }

    fn execute(&mut self, layers: &mut NativeFrameLayers) {
        self.renderer.execute_frame(layers);
    }
}

fn adapter_mut(world: &mut World) -> Option<&mut RenderTransfer> {
    NativeRenderRegistration::get(world)?.execution_mut::<RenderTransfer>()
}

pub fn register_native_views(world: &mut World) {
    let adapter = RenderTransfer::default();
    world.insert_resource(NativeCaptureRequests::new(
        adapter.renderer.capture_requests(),
    ));
    world.insert_resource(NativeCaptureDelivery(
        adapter.renderer.capture_completions(),
    ));
    world.insert_resource(NativeTimingResults::new(adapter.renderer.timings()));
    world.insert_resource(NativePresentedFrames::new(adapter.renderer.presented()));
    world.register_required_components::<Camera, NativeMsaa>();
    if let Some(registration) = NativeRenderRegistration::get(world) {
        registration.set_execution(adapter);
    }
}

pub(crate) fn register_gpu(world: &mut World) {
    let skin = render_gpu::SkinSupport::default();
    world.insert_resource(render_scene::SkinSupport::wrap(skin.clone()));
    match render_gpu::SamplerTable::captured_2026_08_11() {
        Ok(table) => {
            let adapted = table.host_adapted_rows();
            if !adapted.is_empty() {
                diag::info!(
                    World,
                    "drawsurf sampler host adaptation: {} of 24 table rows lift mip filter to linear for anisotropy (rows={adapted:?})",
                    adapted.len()
                );
            }
            world.insert_resource(SamplerTable::new(table));
        }
        Err(cause) => diag::warn!(World, "drawsurf sampler profile: cause={cause:?}"),
    }
    register_native_views(world);
    if let Some(adapter) = adapter_mut(world) {
        adapter.renderer.enable_drawsurf(skin);
    }
    world.init_resource::<ColourWorkingSet>();
}

pub fn set_native_scene_passes(world: &mut World, passes: NativeScenePasses) {
    if let Some(adapter) = adapter_mut(world) {
        adapter.renderer.set_scene_passes(passes);
    }
}

pub(crate) fn register_products_transfer(
    world: &mut World,
    transfer: fn(&mut World, &mut NativeRenderShared),
) {
    if let Some(adapter) = adapter_mut(world) {
        adapter.transfer_products = Some(transfer);
    }
}

pub(crate) fn set_render_stages(
    world: &mut World,
    stages: render_gpu::diag::render_frame_diag::SharedRenderStagesSlot,
) {
    if let Some(adapter) = adapter_mut(world) {
        adapter.renderer.shared_mut().stages = Some(stages);
    }
}
