pub mod diag;
mod extract;
pub mod native_adapter;
mod plugin;
mod resolution;

pub use plugin::RenderPlugin;
pub use resolution::ResolutionRuntime;
pub use extract::RenderProductRuntime;

pub use render_gpu::exit_clip_mode;

pub use native_adapter::NativeCaptureRequests;
pub use render_gpu::RgbaFrame;

pub use render_anim::capture_film_frame;
