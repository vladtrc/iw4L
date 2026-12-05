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

pub mod scene_depth;

pub mod skin_support;
pub mod prepare_status;
pub mod image_handles;
pub mod film;
pub mod model_lighting_atlas;
pub use skin_support::SkinSupport;
pub use prepare_status::{SkinFailure, WorldPresentAck};
pub use model_lighting_atlas::{ModelLightingAtlasTileWrite, ModelLightingAtlasTileWrites, WorldModelLightingAtlas};
pub use device::{NativeAdapter, NativeAdapterInfo, NativeDevice, NativeQueue};
pub use commands::{NativeCommands, NativeRenderContext, NativeTimingRecorder, NativeTimingResults};
pub use native_camera::{NativeCamera, NativeMsaa, NativeSceneCamera, NativeView, NativeViewId, ViewKind, prepare_camera_submission};
pub use gpu_core::texture::TextureHandle;

pub mod hud_frame;

pub mod layers;
pub mod canvas_layer;
