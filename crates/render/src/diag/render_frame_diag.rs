use frame::FrameState;

pub use render_gpu::diag::render_frame_diag::RenderFrameDiag;

use crate::RenderState;

#[derive(Default)]
pub struct RenderDiagRuntime {
    last_gpu_batch: Option<u64>,
}

impl RenderDiagRuntime {
    pub fn update(&mut self, frame: &FrameState, render: &mut RenderState) {
        render_gpu::diag::render_frame_diag::sample_render_frame_diag(
            &render.render_stages_slot,
            &mut render.render_frame_diag,
            Some(&render.timing_results),
            frame.window.as_ref().map(|runtime| &runtime.value),
            &mut self.last_gpu_batch,
        );
    }
}
