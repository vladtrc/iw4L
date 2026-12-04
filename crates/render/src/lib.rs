pub mod diag;
mod extract;
mod plugin;
mod resolution;

pub use plugin::RenderPlugin;

pub use render_gpu::exit_clip_mode;

pub use render_gpu::{NativeCaptureRequest, RgbaFrame};
