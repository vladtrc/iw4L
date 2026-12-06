//! Plain-Rust render domain state owned by the composition root.
use crate::diag::acceptance::{AcceptanceRun, AcceptanceState};
use crate::diag::capture::CaptureQueue;
use crate::native_adapter::RenderTransfer;
use gpu_core::texture::TextureHandle;
use render_contracts::capture::CaptureCompletions;
use render_gpu::diag::render_frame_diag::{RenderFrameDiag, SharedRenderStagesSlot};
use render_gpu::{
    ColourWorkingSet, NativeCaptureRequests, NativePresentedFrames, NativeSurfaceSource,
    NativeTimingResults, PublishedRenderFrame, SamplerTable,
};
use render_scene::RenderSceneState;

pub struct RenderState {
    pub surface_source: Option<NativeSurfaceSource>,
    pub timing_results: NativeTimingResults,
    pub capture_requests: NativeCaptureRequests,
    pub capture_completions: CaptureCompletions<Option<u64>>,
    pub presented_frames: NativePresentedFrames,
    pub colour_working_set: ColourWorkingSet,
    pub sampler_table: Option<SamplerTable>,
    pub published_render_frame: PublishedRenderFrame,
    pub render_frame_diag: RenderFrameDiag,
    pub render_stages_slot: SharedRenderStagesSlot,
    pub capture_queue: CaptureQueue,
    pub acceptance_run: Option<AcceptanceRun>,
    pub(crate) acceptance_state: AcceptanceState,
    pub(crate) scaled_target_snapshot: Option<TextureHandle>,
}

impl RenderState {
    pub fn new(scene: &mut RenderSceneState) -> (Self, RenderTransfer) {
        let skin = render_gpu::SkinSupport::default();
        scene.skin_support = Some(render_scene::SkinSupport::wrap(skin.clone()));
        let sampler_table = match SamplerTable::captured_2026_08_11() {
            Ok(table) => {
                let adapted = table.host_adapted_rows();
                if !adapted.is_empty() {
                    diag::info!(
                        World,
                        "drawsurf sampler host adaptation: {} of 24 table rows lift mip filter to linear for anisotropy (rows={adapted:?})",
                        adapted.len()
                    );
                }
                Some(table)
            }
            Err(cause) => {
                diag::warn!(World, "drawsurf sampler profile: cause={cause:?}");
                None
            }
        };
        let stages = SharedRenderStagesSlot::default();
        let transfer = RenderTransfer::new_drawsurf(skin, stages.clone());
        let state = Self {
            surface_source: None,
            timing_results: transfer.timings(),
            capture_requests: transfer.capture_requests(),
            capture_completions: transfer.capture_completions(),
            presented_frames: transfer.presented(),
            colour_working_set: ColourWorkingSet::default(),
            sampler_table,
            published_render_frame: PublishedRenderFrame::default(),
            render_frame_diag: RenderFrameDiag::default(),
            render_stages_slot: stages,
            capture_queue: CaptureQueue::default(),
            acceptance_run: None,
            acceptance_state: AcceptanceState::default(),
            scaled_target_snapshot: None,
        };
        (state, transfer)
    }

    pub fn deliver_captures(&self) {
        let _ = self.capture_completions.deliver();
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        retiring.hand_over(std::mem::take(&mut self.published_render_frame));
        self.colour_working_set = ColourWorkingSet::default();
        self.scaled_target_snapshot = None;
    }
}
