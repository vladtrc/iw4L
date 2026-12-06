#[derive(Clone, Debug)]
pub struct LodRampDvar {
    pub scale_mid: Option<f32>,
    pub bias_mid: Option<f32>,
    pub scale_last: Option<f32>,
    pub world_unit: Option<f32>,
    pub profiles: crate::scene::LodViewProfiles,
}
impl Default for LodRampDvar {
    fn default() -> Self {
        Self {
            scale_mid: None,
            bias_mid: None,
            scale_last: None,
            world_unit: None,
            profiles: crate::scene::LodViewProfiles::new(false),
        }
    }
}
impl LodRampDvar {
    pub fn args(&self) -> crate::assemble::drawsurf::tess::smodel::LodRampArgs {
        crate::assemble::drawsurf::tess::smodel::LodRampArgs {
            scale_mid: self.scale_mid,
            bias_mid: self.bias_mid,
            scale_last: self.scale_last,
            world_unit: self.world_unit,
            profiles: self.profiles.snapshot(),
            no_lod_cull_out: false,
        }
    }
}

pub use crate::scene::LodRampSkinnedDvar;

pub fn update_lod_parms(
    tan_half_fov_y: f32,
    rigid: &mut LodRampDvar,
    skinned: &mut LodRampSkinnedDvar,
) {
    rigid.profiles.update(tan_half_fov_y);
    skinned.profiles.update(tan_half_fov_y);
}
