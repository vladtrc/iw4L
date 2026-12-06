//! `iw_gpu` — Retained GPU World, Uber-16 shaders, GPU Compute Frustum Culling,
//! GPU Compute Skinning, and native wgpu/Vulkan rendering layer.
//!
//! Architectural boundary: consumes cooked asset products and immutable render
//! frame snapshots; owns all GPU residency, compute culling, and pass encoding.

pub use gpu_core as core;
pub use render as adapter;
pub use render_frontend::presentation_anim as anim;
pub use render_frame as contracts;
pub use render_frame as frame;
pub use render_frontend as frontend;
pub use render_frontend::presentation_fx as fx;
pub use render_gpu as gpu;
pub use render_material as material;
pub use render_material::uber;
pub use render_frontend::scene;
