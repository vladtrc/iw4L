use crate::contracts::SurfaceSamplerInputs;
use asset_material::runtime::PortId;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TextureBindIdentity {
    pub port: PortId,
    pub local: u64,
    pub code: u64,
    pub surface: SurfaceSamplerInputs,
}
