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
pub struct NativeFrameState<Id: Send + Sync + 'static, CaptureId: Send + Sync + 'static = Id> {
    pub clear: crate::camera_state::ClearColor,
    pub manual_views: crate::NativeTextureViews,
    pub source: Option<crate::surface::NativeSurfaceSource>,
    pub commands: crate::commands::NativeCommands,
    pub timing: Option<crate::commands::NativeTimingRecorder>,
    pub timing_results: crate::commands::NativeTimingResults,
    pub frame_number: u64,
    pub views: std::collections::BTreeMap<Id, crate::native_camera::FrameCamera>,
    pub camera_order: Vec<crate::native_camera::OrderedCamera<Id>>,
    pub outputs: FrameOutputs,
    pub capture: CaptureState<CaptureId>,
    pub capture_completions: CaptureCompletions<CaptureId>,
    pub allocations: NativeViewAllocations,
    pub depth_allocations: crate::scene_depth::SceneDepthAllocations,
    pub presenter: Option<PresentBlitter>,
    pub window: NativeWindowFrame,
    pub surface: NativeSurfaceState,
}

impl<Id: Send + Sync + 'static, CaptureId: Send + Sync + 'static> Default
    for NativeFrameState<Id, CaptureId>
{
    fn default() -> Self {
        Self {
            clear: Default::default(),
            manual_views: Default::default(),
            source: None,
            commands: Default::default(),
            timing: None,
            timing_results: Default::default(),
            frame_number: 0,
            views: Default::default(),
            camera_order: Vec::new(),
            outputs: Default::default(),
            capture: Default::default(),
            capture_completions: Default::default(),
            allocations: Default::default(),
            depth_allocations: Default::default(),
            presenter: None,
            window: Default::default(),
            surface: Default::default(),
        }
    }
}
