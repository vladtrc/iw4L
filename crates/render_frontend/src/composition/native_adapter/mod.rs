mod native_camera_extract;

use frame::FrameState;
use frame::render_runtime::ScopeBoundaries;
use render_frontend::RenderFrontendState;
use render_frontend::scene::RenderSceneState;
use render_gpu::contracts::{
    capture::CaptureCompletions, device::NativeGpuHandles, layers::NativeFrameLayers,
};
use render_gpu::{NativeRenderer, NativeScenePasses, SkinSupport};

use render_gpu::{NativeCaptureRequests, NativePresentedFrames, NativeTimingResults};

use crate::composition::RenderState;
use render_gpu::resources::scaled_target::{ExtractedScaledTarget, ScaledTargetChannel};

#[derive(Default)]
pub struct RenderTransfer {
    renderer: NativeRenderer,
    scaled_target: ScaledTargetChannel,
}

impl RenderTransfer {
    pub(crate) fn new_drawsurf(skin: SkinSupport) -> Self {
        let mut renderer = NativeRenderer::default();
        renderer.enable_drawsurf(skin);
        Self {
            renderer,
            scaled_target: ScaledTargetChannel::default(),
        }
    }

    pub fn scaled_target_layer(&self) -> ExtractedScaledTarget {
        self.scaled_target.layer()
    }

    pub fn capture_requests(&self) -> NativeCaptureRequests {
        self.renderer.capture_requests()
    }

    pub fn capture_completions(&self) -> CaptureCompletions {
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
        hud_frame: &render_gpu::contracts::hud_frame::HudTessGpuFrame,
        render: &mut RenderState,
        boundaries: ScopeBoundaries,
    ) {
        if self.renderer.drawsurf_enabled() {
            self.renderer.apply_scope_boundaries(boundaries);
            self.renderer.transfer_hud(hud_frame);
        }
        {
            let state = self.renderer.frame_mut();
            state.clear = render_gpu::contracts::camera_state::ClearColor(scene.clear_color.0);
            state.manual_views = scene.texture_views.clone();
            state.source = render.surface_source.clone();
            if let Some(source) = state.source.as_ref() {
                if let Err(error) = source.refresh() {
                    diag::error!(World, "native surface recreation: {error}");
                }
            }
            extract_native_window(frame, state);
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
        transfer_products(frontend, render, self.renderer.shared_mut());
        self.scaled_target.publish(
            render.scaled_target_snapshot.clone(),
            scene
                .cameras
                .present
                .is_some()
                .then_some(crate::scene::VIEW_ID_PRESENT),
        );
    }

    pub fn execute(&mut self, layers: &mut NativeFrameLayers) {
        self.renderer.execute_frame(layers);
    }
}

pub(crate) fn transfer_products(
    frontend: &mut RenderFrontendState,
    render_state: &mut RenderState,
    render: &mut render_gpu::NativeRenderShared,
) {
    extract_gpu_load_progress(frontend, render_state, render);
    crate::composition::extract::extract_exact_colour(render_state, render);
    crate::composition::extract::extract_image_handles(frontend, render);
    crate::composition::extract::extract_postfx(frontend, render_state, render);
}

fn extract_gpu_load_progress(
    frontend: &mut RenderFrontendState,
    render_state: &mut RenderState,
    render: &render_gpu::NativeRenderShared,
) {
    let working_set = &render.working_set;
    let warmup = &render.warmup;
    let skin_failure = &render.skin_failure;
    let present_ack = &render.present_ack;
    use render_frontend::prepare::scene::world_gpu::OverlayWarmup;

    render_state.colour_working_set = *working_set;
    let progress = &mut frontend.gpu_load_progress;
    progress.skin_failure = skin_failure.reason;
    progress.presented_at = present_ack.at;
    progress.waiting_n = warmup.total.saturating_sub(warmup.ready);
    progress.pipeline_n = warmup.total;
    progress.warmup = OverlayWarmup {
        initialized: warmup.initialized,
        total: warmup.total,
        ready: warmup.ready,
    };
    progress.working_hits = working_set.hits;
    progress.working_not_ready = working_set.pipeline_not_ready;
}

use render_gpu::NativeFrameState;
use render_gpu::contracts::window_frame::update_window_frame;

pub fn extract_native_window(frame: &FrameState, state: &mut NativeFrameState) {
    update_window_frame(&mut state.window, frame.window.as_ref());
}
