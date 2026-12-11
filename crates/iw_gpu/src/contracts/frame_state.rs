//! Per-frame GPU ownership, independent of any world or system registry.
use crate::contracts::{
    capture::{CaptureCompletions, CaptureState},
    native_outputs::FrameOutputs,
    native_view_alloc::NativeViewAllocations,
    surface::NativeSurfaceState,
    window_frame::NativeWindowFrame,
};
use crate::resources::present::PresentBlitter;

/// Output attachments and capture views are destroyed before the surface.
#[derive(Default)]
pub struct NativeFrameState {
    pub clear: crate::contracts::camera_state::ClearColor,
    pub manual_views: crate::contracts::NativeTextureViews,
    pub source: Option<crate::contracts::surface::NativeSurfaceSource>,
    pub commands: crate::contracts::commands::NativeCommands,
    pub timing: Option<crate::contracts::commands::NativeTimingRecorder>,
    pub timing_results: crate::contracts::commands::NativeTimingResults,
    pub frame_number: u64,
    pub views: crate::contracts::native_camera::NativeFrameViews,
    pub camera_order: Vec<crate::contracts::native_camera::OrderedCamera>,
    pub outputs: FrameOutputs,
    pub capture: CaptureState,
    pub capture_completions: CaptureCompletions,
    pub allocations: NativeViewAllocations,
    pub depth_allocations: crate::contracts::scene_depth::SceneDepthAllocations,
    pub presenter: Option<PresentBlitter>,
    pub window: NativeWindowFrame,
    pub surface: NativeSurfaceState,
}
