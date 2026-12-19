use frame::FrameState;

pub use render_gpu::diag::render_frame_diag::RenderFrameDiag;

use crate::composition::RenderState;

#[derive(Default)]
pub struct RenderDiagRuntime {
    last_gpu_batch: Option<u64>,
}

impl RenderDiagRuntime {
    pub fn update(&mut self, _frame: &FrameState, render: &mut RenderState) {
        render_gpu::diag::render_frame_diag::sample_render_frame_diag(
            &mut render.render_frame_diag,
            Some(&render.timing_results),
            &mut self.last_gpu_batch,
        );
    }
}
