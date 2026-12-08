use frame::pose::{LocalPose, WorldPose};
use render_gpu::contracts::native_camera::NativeViewId;
use render_gpu::resources::colour::Rgba;

pub use render_gpu::contracts::camera_state::*;
pub use render_gpu::contracts::camera_state::{
    Camera as CameraState, Projection as ProjectionState,
};

pub const VIEW_ID_SCENE: NativeViewId = NativeViewId(1);
pub const VIEW_ID_FRONTEND: NativeViewId = NativeViewId(2);
pub const VIEW_ID_PRESENT: NativeViewId = NativeViewId(3);
pub const VIEW_ID_LOADING: NativeViewId = NativeViewId(4);
pub const VIEW_ID_OVERLAY_UI: NativeViewId = NativeViewId(5);

#[derive(Clone, Copy, Debug)]
pub struct ClearColor(pub Rgba);

impl Default for ClearColor {
    fn default() -> Self {
        Self(render_gpu::contracts::camera_state::ClearColor::default().0)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Camera(pub CameraState);

impl std::ops::Deref for Camera {
    type Target = CameraState;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Camera {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Clone, Debug, Default)]
pub struct Projection(pub ProjectionState);

impl Projection {
    pub fn orthographic() -> Self {
        Self(ProjectionState::orthographic())
    }
}
impl std::ops::Deref for Projection {
    type Target = ProjectionState;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for Projection {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Camera3d {
    pub depth_clear: Option<f32>,
}

impl Default for Camera3d {
    fn default() -> Self {
        Self {
            depth_clear: Some(0.0),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneVisibility {
    #[default]
    Visible,
    Hidden,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NativeMsaa(pub render_gpu::contracts::NativeMsaa);

#[allow(non_upper_case_globals)]
impl NativeMsaa {
    pub const Off: Self = Self(render_gpu::contracts::NativeMsaa::Off);
    pub const Sample2: Self = Self(render_gpu::contracts::NativeMsaa::Sample2);
    pub const Sample4: Self = Self(render_gpu::contracts::NativeMsaa::Sample4);
    pub const Sample8: Self = Self(render_gpu::contracts::NativeMsaa::Sample8);
    pub fn samples(&self) -> u32 {
        self.0.samples()
    }
}

#[derive(Clone, Debug)]
pub struct MatchSceneCamera {
    pub host_pose: LocalPose,
    pub fly: crate::scene::camera::FlyCamera,
    pub world: crate::scene::camera::CameraWorld,
    pub lens_pose: LocalPose,
    pub lens_world_pose: WorldPose,
    pub camera: Camera,
    pub camera3d: Camera3d,
    pub projection: Projection,
    pub msaa: NativeMsaa,
    pub display_encoded: bool,
}

impl MatchSceneCamera {
    pub fn recompute_world_pose(&mut self) {
        self.lens_world_pose = self
            .lens_pose
            .world_pose(WorldPose(self.host_pose.affine()));
    }
}

/// Active 3D match camera (FlyCamera host + FpvLens child). Scoped to `MatchScope::Live`.
#[derive(Clone, Debug, Default)]
pub struct ActiveSceneCamera(pub Option<MatchSceneCamera>);

impl ActiveSceneCamera {
    pub fn get(&self) -> Option<&MatchSceneCamera> {
        self.0.as_ref()
    }

    pub fn get_mut(&mut self) -> Option<&mut MatchSceneCamera> {
        self.0.as_mut()
    }

    pub fn host_pose(&self) -> Option<LocalPose> {
        self.0.as_ref().map(|cam| cam.host_pose)
    }

    pub fn active_3d(&self) -> Option<(&Camera, &WorldPose)> {
        self.0
            .as_ref()
            .filter(|cam| cam.camera.is_active)
            .map(|cam| (&cam.camera, &cam.lens_world_pose))
    }

    pub fn projection(&self) -> Option<&Projection> {
        self.0.as_ref().map(|cam| &cam.projection)
    }

    pub fn fpv_view(&self) -> Option<(&WorldPose, &Projection, &Camera)> {
        self.0
            .as_ref()
            .map(|cam| (&cam.lens_world_pose, &cam.projection, &cam.camera))
    }
}

#[derive(Clone, Debug)]
pub struct OverlayCameraSlot {
    pub camera: Camera,
    pub projection: Projection,
    pub camera3d: Option<Camera3d>,
    pub msaa: NativeMsaa,
    pub display_encoded: bool,
    pub ui_camera: bool,
}

impl OverlayCameraSlot {
    pub fn overlay_2d(camera: CameraState, ui_camera: bool) -> Self {
        Self {
            camera: Camera(camera),
            projection: Projection::orthographic(),
            camera3d: None,
            msaa: NativeMsaa::default(),
            display_encoded: false,
            ui_camera,
        }
    }

    pub fn scene_3d(
        camera: CameraState,
        msaa: NativeMsaa,
        display_encoded: bool,
        ui_camera: bool,
    ) -> Self {
        Self {
            camera: Camera(camera),
            projection: Projection::default(),
            camera3d: Some(Camera3d::default()),
            msaa,
            display_encoded,
            ui_camera,
        }
    }
}

/// App-lifetime singleton overlay / frontend / presentation cameras and loading overlay identity.
#[derive(Clone, Debug, Default)]
pub struct SceneCameras {
    pub frontend: Option<OverlayCameraSlot>,
    pub present: Option<OverlayCameraSlot>,
    pub loading: Option<OverlayCameraSlot>,
    pub overlay_ui: Option<OverlayCameraSlot>,
    pub loading_overlay: Option<(String, u64)>,
}

impl SceneCameras {
    pub fn overlay_slots(&self) -> [(NativeViewId, Option<&OverlayCameraSlot>); 4] {
        [
            (VIEW_ID_FRONTEND, self.frontend.as_ref()),
            (VIEW_ID_PRESENT, self.present.as_ref()),
            (VIEW_ID_LOADING, self.loading.as_ref()),
            (VIEW_ID_OVERLAY_UI, self.overlay_ui.as_ref()),
        ]
    }

    pub fn overlay_slots_mut(&mut self) -> [&mut Option<OverlayCameraSlot>; 4] {
        [
            &mut self.frontend,
            &mut self.present,
            &mut self.loading,
            &mut self.overlay_ui,
        ]
    }
}
