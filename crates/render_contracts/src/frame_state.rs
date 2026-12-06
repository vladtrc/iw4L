//! Per-frame GPU ownership, independent of any world or system registry.
use crate::{
    capture::{CaptureCompletions, CaptureState},
    native_outputs::FrameOutputs,
    native_view_alloc::NativeViewAllocations,
    surface::NativeSurfaceState,
    window_frame::NativeWindowFrame,
};
use gpu_core::present::PresentBlitter;

/// Output attachments and capture views are destroyed before the surface.
#[derive(Default)]
pub struct NativeFrameState {
    pub clear: crate::camera_state::ClearColor,
    pub manual_views: crate::NativeTextureViews,
    pub source: Option<crate::surface::NativeSurfaceSource>,
    pub commands: crate::commands::NativeCommands,
    pub timing: Option<crate::commands::NativeTimingRecorder>,
    pub timing_results: crate::commands::NativeTimingResults,
    pub frame_number: u64,
    pub views: crate::native_camera::NativeFrameViews,
    pub camera_order: Vec<crate::native_camera::OrderedCamera>,
    pub outputs: FrameOutputs,
    pub capture: CaptureState,
    pub capture_completions: CaptureCompletions,
    pub allocations: NativeViewAllocations,
    pub depth_allocations: crate::scene_depth::SceneDepthAllocations,
    pub presenter: Option<PresentBlitter>,
    pub window: NativeWindowFrame,
    pub surface: NativeSurfaceState,
}
