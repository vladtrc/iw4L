#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmodelSurfPath {
    Rigid,
    Skinned,
}

#[must_use]
pub const fn smodel_surf_type(path: SmodelSurfPath) -> u8 {
    match path {
        SmodelSurfPath::Rigid => 2,
        SmodelSurfPath::Skinned => 5,
    }
}

#[must_use]
pub const fn smodel_surf_sun_shadow_emits(material_plus_4: u8) -> bool {
    material_plus_4 & 0xc0 != 0
}
