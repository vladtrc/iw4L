use crate::camera_state::{Camera, CameraOutputMode, ClearColorConfig, NormalizedRenderTarget};
use glam::{Mat4, UVec2, UVec4};
use gpu_core::{present::SourceColour, wgpu};
use runtime_contracts::{pose::WorldPose, window::NativeWindowId};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NativeMsaa {
    Off = 1,
    Sample2 = 2,
    #[default]
    Sample4 = 4,
    Sample8 = 8,
}

impl NativeMsaa {
    pub fn samples(&self) -> u32 {
        *self as u32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewKind {
    Scene,
    Overlay,
}

/// Complete camera submission contract. The main-world projection adapter
/// publishes this value; no render-framework camera component is consumed.
#[derive(Clone, Copy)]
pub struct NativeCamera {
    pub kind: ViewKind,
    pub target: Option<NormalizedRenderTarget>,
    pub physical_target_size: Option<UVec2>,
    pub viewport: Option<[u32; 4]>,
    pub order: isize,
    pub output_mode: CameraOutputMode,
    pub clear_color: ClearColorConfig,
    pub sorted_camera_index_for_target: usize,
    pub usage: wgpu::TextureUsages,
}

#[derive(Clone, Copy)]
pub struct NativeView {
    pub clip_from_world: Mat4,
    pub target_format: wgpu::TextureFormat,
    pub viewport: UVec4,
    pub source: SourceColour,
}

#[derive(Clone, Copy)]
pub struct NativeSceneCamera {
    pub depth_clear: Option<f32>,
}

/// Build a complete view submission from explicit camera data, independent
/// of entity lookup and the frame scheduler.
pub fn prepare_camera_submission(
    camera: &Camera,
    pose: WorldPose,
    kind: ViewKind,
    primary: Option<NativeWindowId>,
    display_encoded: bool,
) -> Option<(NativeCamera, NativeView)> {
    if !camera.is_active {
        return None;
    }
    let rect = camera.physical_viewport_rect()?;
    let size = camera.physical_viewport_size()?;
    let target_size = camera.physical_target_size()?;
    if target_size.x == 0 || target_size.y == 0 || size.x == 0 || size.y == 0 {
        return None;
    }
    let source = if display_encoded {
        SourceColour::Srgb
    } else {
        camera.source
    };
    let target_format = if camera.hdr {
        wgpu::TextureFormat::Rgba16Float
    } else if source == SourceColour::Srgb {
        wgpu::TextureFormat::Rgba8Unorm
    } else {
        wgpu::TextureFormat::Rgba8UnormSrgb
    };
    Some((
        NativeCamera {
            kind,
            target: camera.target.normalize(primary),
            physical_target_size: Some(target_size),
            viewport: camera.viewport.as_ref().map(|v| {
                [
                    v.physical_position.x,
                    v.physical_position.y,
                    v.physical_size.x,
                    v.physical_size.y,
                ]
            }),
            order: camera.order,
            output_mode: camera.output_mode,
            clear_color: camera.clear_color,
            sorted_camera_index_for_target: 0,
            usage: camera.usage,
        },
        NativeView {
            clip_from_world: camera.clip_from_view() * pose.try_inverse_matrix()?,
            target_format,
            viewport: UVec4::new(rect.min.x, rect.min.y, size.x, size.y),
            source,
        },
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativeViewId(pub u64);

pub type NativeFrameViews = std::collections::BTreeMap<NativeViewId, FrameCamera>;

/// A scheduled view is a plain record. The host supplies a deterministic tie
/// breaker for identifiers, rather than depending on any entity store.
pub struct OrderedCamera<Id> {
    pub id: Id,
    pub order: isize,
    pub target: Option<NormalizedRenderTarget>,
    pub output_mode: CameraOutputMode,
    pub target_index: usize,
}

pub fn order_cameras<Id>(cameras: &mut [OrderedCamera<Id>], tie_break: impl Fn(&Id) -> u64) {
    cameras.sort_by_key(|camera| (camera.order, camera.target, tie_break(&camera.id)));
    let mut counts = std::collections::HashMap::new();
    for camera in cameras {
        camera.target_index = camera.target.map_or(0, |target| {
            let count = counts.entry(target).or_insert(0);
            let index = *count;
            *count += 1;
            index
        });
    }
}

/// Native owner of a submitted camera and its frame-local GPU target. The
/// temporary ECS-facing pass adapter can borrow or clone its handles.
pub struct FrameCamera {
    pub camera: NativeCamera,
    pub view: NativeView,
    pub msaa: NativeMsaa,
    pub scene: Option<NativeSceneCamera>,
    pub target: Option<crate::FrameViewTarget>,
    pub depth: Option<crate::scene_depth::SceneDepthTexture>,
}

pub fn order_frame_cameras<Id: Copy + Ord>(
    views: &mut std::collections::BTreeMap<Id, FrameCamera>,
    sorted: &mut Vec<OrderedCamera<Id>>,
    tie_break: impl Fn(&Id) -> u64,
) {
    sorted.clear();
    sorted.extend(views.iter().map(|(&id, view)| OrderedCamera {
        id,
        order: view.camera.order,
        target: view.camera.target,
        output_mode: view.camera.output_mode,
        target_index: 0,
    }));
    order_cameras(sorted, tie_break);
    for view in sorted {
        views
            .get_mut(&view.id)
            .expect("native camera")
            .camera
            .sorted_camera_index_for_target = view.target_index;
    }
}
