use bevy_ecs::prelude::{Component, Resource};
use frame::pose::LocalPose;
use gpu_core::colour::Rgba;

pub use render_contracts::camera_state::*;
pub use render_contracts::camera_state::{Camera as CameraState, Projection as ProjectionState};

#[derive(Resource, Clone, Copy, Debug)]
pub struct ClearColor(pub Rgba);

impl Default for ClearColor {
    fn default() -> Self {
        Self(render_contracts::camera_state::ClearColor::default().0)
    }
}

#[derive(Component, Clone, Debug, Default)]
#[require(LocalPose)]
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

#[derive(Component, Clone, Debug, Default)]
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

#[derive(Component, Clone, Copy, Debug, Default)]
#[require(Camera, Projection = Projection::orthographic())]
pub struct Camera2d;

#[derive(Component, Clone, Copy, Debug)]
#[require(Camera, Projection)]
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

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneVisibility {
    #[default]
    Visible,
    Hidden,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NativeMsaa(pub render_contracts::NativeMsaa);

#[allow(non_upper_case_globals)]
impl NativeMsaa {
    pub const Off: Self = Self(render_contracts::NativeMsaa::Off);
    pub const Sample2: Self = Self(render_contracts::NativeMsaa::Sample2);
    pub const Sample4: Self = Self(render_contracts::NativeMsaa::Sample4);
    pub const Sample8: Self = Self(render_contracts::NativeMsaa::Sample8);
    pub fn samples(&self) -> u32 {
        self.0.samples()
    }
}
