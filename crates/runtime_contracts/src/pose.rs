//! CPU-side affine pose values independent of the window and graphics backend.

use glam::{Affine3A, Mat3, Mat4, Quat, Vec3};

#[cfg_attr(
    feature = "bevy-compat",
    derive(bevy_ecs::prelude::Component),
    require(WorldPose)
)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalPose {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl Default for LocalPose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl LocalPose {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };

    pub fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            ..Self::IDENTITY
        }
    }

    pub fn from_matrix(matrix: Mat4) -> Self {
        let (scale, rotation, translation) = matrix.to_scale_rotation_translation();
        Self {
            translation,
            rotation,
            scale,
        }
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn forward(self) -> Vec3 {
        self.rotation * Vec3::NEG_Z
    }
    pub fn back(self) -> Vec3 {
        self.rotation * Vec3::Z
    }
    pub fn right(self) -> Vec3 {
        self.rotation * Vec3::X
    }
    pub fn left(self) -> Vec3 {
        self.rotation * Vec3::NEG_X
    }
    pub fn up(self) -> Vec3 {
        self.rotation * Vec3::Y
    }

    pub fn rotate_z(&mut self, radians: f32) {
        self.rotation = Quat::from_rotation_z(radians) * self.rotation;
    }

    pub fn rotate_local_x(&mut self, radians: f32) {
        self.rotation *= Quat::from_rotation_x(radians);
    }

    pub fn look_at(&mut self, target: Vec3, up: Vec3) {
        let back = (self.translation - target)
            .try_normalize()
            .unwrap_or(Vec3::Z);
        let up = up.try_normalize().unwrap_or(Vec3::Y);
        let right = up
            .cross(back)
            .try_normalize()
            .unwrap_or_else(|| back.any_orthonormal_vector());
        self.rotation = Quat::from_mat3(&Mat3::from_cols(right, back.cross(right), back));
    }

    pub fn transform_point(self, point: Vec3) -> Vec3 {
        self.rotation * (self.scale * point) + self.translation
    }

    pub fn to_matrix(self) -> Mat4 {
        self.matrix()
    }

    pub fn affine(self) -> Affine3A {
        Affine3A::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }

    pub fn matrix(self) -> Mat4 {
        Mat4::from(self.affine())
    }

    pub fn world_pose(self, parent: WorldPose) -> WorldPose {
        WorldPose(parent.0 * self.affine())
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Component))]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorldPose(pub Affine3A);

impl Default for WorldPose {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl WorldPose {
    pub const IDENTITY: Self = Self(Affine3A::IDENTITY);

    pub fn matrix(self) -> Mat4 {
        Mat4::from(self.0)
    }

    pub fn affine(self) -> Affine3A {
        self.0
    }
    pub fn to_matrix(self) -> Mat4 {
        self.matrix()
    }
    pub fn translation(self) -> Vec3 {
        self.0.translation.into()
    }
    pub fn forward(self) -> Vec3 {
        -Vec3::from(self.0.matrix3.z_axis).normalize()
    }
    pub fn right(self) -> Vec3 {
        Vec3::from(self.0.matrix3.x_axis).normalize()
    }
    pub fn up(self) -> Vec3 {
        Vec3::from(self.0.matrix3.y_axis).normalize()
    }
    pub fn rotation(self) -> Quat {
        self.to_scale_rotation_translation().1
    }
    pub fn to_scale_rotation_translation(self) -> (Vec3, Quat, Vec3) {
        self.0.to_scale_rotation_translation()
    }

    pub fn try_inverse_matrix(self) -> Option<Mat4> {
        let determinant = self.0.matrix3.determinant();
        if !determinant.is_finite() || determinant == 0.0 {
            return None;
        }
        let inverse = Mat4::from(self.0.inverse());
        inverse.is_finite().then_some(inverse)
    }
}

/// Scratch owner for a hierarchy of local poses. A caller supplies the
/// topology and receives world poses without depending on a component store.
pub struct PoseHierarchy<Id> {
    nodes: std::collections::HashMap<Id, (LocalPose, Option<Id>)>,
    world: std::collections::HashMap<Id, WorldPose>,
    path: Vec<Id>,
}

impl<Id> Default for PoseHierarchy<Id> {
    fn default() -> Self {
        Self {
            nodes: Default::default(),
            world: Default::default(),
            path: Vec::new(),
        }
    }
}

impl<Id: Copy + Eq + std::hash::Hash> PoseHierarchy<Id> {
    pub fn rebuild(&mut self, nodes: impl IntoIterator<Item = (Id, LocalPose, Option<Id>)>) {
        self.nodes.clear();
        self.world.clear();
        self.nodes.extend(
            nodes
                .into_iter()
                .map(|(id, local, parent)| (id, (local, parent))),
        );
        for &id in self.nodes.keys() {
            self.path.clear();
            let mut current = id;
            let mut parent_world = loop {
                if let Some(&world) = self.world.get(&current) {
                    break world;
                }
                let Some(&(_, parent)) = self.nodes.get(&current) else {
                    break WorldPose::IDENTITY;
                };
                assert!(self.path.len() < self.nodes.len(), "cyclic pose hierarchy");
                self.path.push(current);
                match parent {
                    Some(parent) => current = parent,
                    None => break WorldPose::IDENTITY,
                }
            };
            while let Some(id) = self.path.pop() {
                parent_world = self.nodes[&id].0.world_pose(parent_world);
                self.world.insert(id, parent_world);
            }
        }
    }

    pub fn poses(&self) -> impl Iterator<Item = (Id, WorldPose)> + '_ {
        self.world.iter().map(|(&id, &pose)| (id, pose))
    }
}
