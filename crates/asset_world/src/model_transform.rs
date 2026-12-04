use glam::{Mat4, Quat, Vec3};

/// Local model placement, independent of the presentation system.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelTransform {
    pub translation: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

impl ModelTransform {
    pub fn to_matrix(&self) -> Mat4 {
        Mat4::from_scale_rotation_translation(self.scale, self.rotation, self.translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_placement_applies_scale_rotation_then_translation() {
        let transform = ModelTransform {
            translation: Vec3::new(10.0, 20.0, 30.0),
            rotation: Quat::from_rotation_z(std::f32::consts::FRAC_PI_2),
            scale: Vec3::new(2.0, 3.0, 4.0),
        };
        let actual = transform.to_matrix().transform_point3(Vec3::X);
        assert!(actual.abs_diff_eq(Vec3::new(10.0, 22.0, 30.0), 1e-5));
    }
}
