mod native_camera_extract;
mod native_window_frame;

use frame::FrameState;
use frame::render_runtime::ScopeBoundaries;
use render_contracts::{
    capture::CaptureCompletions, device::NativeGpuHandles, layers::NativeFrameLayers,
};
use render_frontend::RenderFrontendState;
use render_gpu::diag::render_frame_diag::SharedRenderStagesSlot;
use render_gpu::{NativeRenderer, NativeScenePasses, SkinSupport};
use render_scene::RenderSceneState;

pub use render_gpu::{
    ColourWorkingSet, NativeCaptureRequests, NativePresentedFrames, NativeSurfaceSource,
    NativeTimingResults, PublishedRenderFrame, SamplerTable,
};

use crate::RenderState;
use crate::resolution::ExtractedScaledTarget;

#[derive(Default)]
pub struct RenderTransfer {
    renderer: NativeRenderer,
}

impl RenderTransfer {
    pub(crate) fn new_drawsurf(skin: SkinSupport, stages: SharedRenderStagesSlot) -> Self {
        let mut renderer = NativeRenderer::default();
        renderer.enable_drawsurf(skin);
        renderer.shared_mut().stages = Some(stages);
        Self { renderer }
    }

    pub fn capture_requests(&self) -> NativeCaptureRequests {
        self.renderer.capture_requests()
    }

    pub fn capture_completions(&self) -> CaptureCompletions<Option<u64>> {
        self.renderer.capture_completions()
    }

    pub fn timings(&self) -> NativeTimingResults {
        self.renderer.timings()
    }

    pub fn presented(&self) -> NativePresentedFrames {
        self.renderer.presented()
    }

    pub fn initialize(&mut self, gpu: NativeGpuHandles) {
        self.renderer.initialize_gpu(gpu);
    }

    pub fn set_scene_passes(&mut self, passes: NativeScenePasses) {
        self.renderer.set_scene_passes(passes);
    }

    pub fn transfer(
        &mut self,
        frame: &FrameState,
        scene: &mut RenderSceneState,
        frontend: &mut RenderFrontendState,
        hud: &hud::HudState,
        render: &mut RenderState,
        boundaries: ScopeBoundaries,
        layers: &mut NativeFrameLayers,
    ) {
        use render_gpu::diag::render_frame_diag::{begin_transfer, finish_transfer};
        let stages = self.renderer.shared_mut().stages.clone();
        begin_transfer(stages.as_ref());
        let started = std::time::Instant::now();
        if self.renderer.drawsurf_enabled() {
            self.renderer.apply_scope_boundaries(boundaries);
            self.renderer.transfer_hud(&hud.gpu_frame);
        }
        {
            let state = self.renderer.frame_mut();
            state.clear = render_contracts::camera_state::ClearColor(scene.clear_color.0);
            state.manual_views = scene.texture_views.0.clone();
            state.source = render.surface_source.clone();
            if let Some(source) = state.source.as_ref() {
                if let Err(error) = source.refresh() {
                    diag::error!(World, "native surface recreation: {error}");
                }
            }
            native_window_frame::extract_native_window(frame, state);
            native_camera_extract::extract_native_cameras(frame, scene, &mut state.views);
        }
        self.renderer.transfer_pending_captures();
        self.renderer
            .transfer_tiles(&mut scene.model_lighting_atlas_writes);
        let ready = render_frontend::prepare::scene::spawn::transfer_world(
            frontend,
            self.renderer.gpu_device(),
        );
        self.renderer.set_world_ready(ready);
        crate::plugin::transfer_products(frontend, render, self.renderer.shared_mut());
        if let Some(scaled) = layers
            .scaled_background
            .as_mut()
            .and_then(|layer| (&mut **layer as &mut dyn std::any::Any).downcast_mut::<ExtractedScaledTarget>())
        {
            scaled.transfer(render, scene);
        }
        finish_transfer(stages.as_ref(), started.elapsed().as_secs_f32() * 1000.0);
    }

    pub fn execute(&mut self, layers: &mut NativeFrameLayers) {
        self.renderer.execute_frame(layers);
    }
}
