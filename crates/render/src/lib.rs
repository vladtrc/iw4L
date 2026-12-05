pub mod diag;
mod extract;
pub mod native_adapter;
mod plugin;
mod resolution;
pub mod state;

pub use diag::acceptance::update_acceptance;
pub use extract::RenderProductRuntime;
pub use native_adapter::{NativeCaptureRequests, RenderTransfer};
pub use plugin::{update_overhead_posed_models, update_overhead_posed_players};
pub use resolution::{ExtractedScaledTarget, ResolutionRuntime};
pub use state::RenderState;

pub use render_gpu::RgbaFrame;
pub use render_gpu::exit_clip_mode;

pub use render_anim::capture_film_frame;
