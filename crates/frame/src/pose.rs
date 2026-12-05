use bevy_ecs::prelude::Component;
use glam::{Mat4, Quat, Vec3};
pub use runtime_contracts::pose::{
    LocalPose as LocalPoseValue, PoseHierarchy, WorldPose as WorldPoseValue,
};

#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
#[require(WorldPose)]
pub struct LocalPose(pub LocalPoseValue);

impl LocalPose {
    pub const IDENTITY: Self = Self(LocalPoseValue::IDENTITY);
    pub fn from_translation(value: Vec3) -> Self {
        Self(LocalPoseValue::from_translation(value))
    }
    pub fn from_matrix(value: Mat4) -> Self {
        Self(LocalPoseValue::from_matrix(value))
    }
    pub fn with_rotation(self, value: Quat) -> Self {
        Self(self.0.with_rotation(value))
    }
}
impl std::ops::Deref for LocalPose {
    type Target = LocalPoseValue;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for LocalPose {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct WorldPose(pub WorldPoseValue);
impl WorldPose {
    pub const IDENTITY: Self = Self(WorldPoseValue::IDENTITY);
}
impl std::ops::Deref for WorldPose {
    type Target = WorldPoseValue;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for WorldPose {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
