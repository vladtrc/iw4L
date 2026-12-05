//! Renderer-facing value contracts. The default build has no application
//! framework, ECS, or scheduler dependency.
pub mod camera_state;
pub mod native_camera;
mod native_texture_views;
mod native_view_target;
mod projection;
pub use native_texture_views::{NativeTextureView, NativeTextureViews};
pub use native_view_target::FrameViewTarget;
pub use projection::publish_projection;

pub mod native_outputs;
pub mod native_view_alloc;

pub mod presentation;

pub mod capture;

pub mod surface;
pub mod window_frame;

mod frame_state;
pub use frame_state::NativeFrameState;

pub mod commands;
pub mod device;
