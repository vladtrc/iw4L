use super::{
    MaterialRefusal, PortId, RemapResolution, RuntimeMaterial, RuntimeMaterialCatalog,
    RuntimeTechnique, RuntimeTechniqueSetId, TechType,
};

pub const WATER_SHEETING_MATERIAL: &str = "watersheeting_color_distort_blur";
pub const ALTERNATE_FILM_MATERIAL: &str = "postfx_color2";

pub const POSTFX_MATERIALS: &[&str] = &[
    ALTERNATE_FILM_MATERIAL,
    "dof_downsample",
    "dof_near_coc",
    "small_blur",
    "postfx_dof_color2",
    "filter_symmetric_1",
    "filter_symmetric_2",
    "filter_symmetric_3",
    "filter_symmetric_4",
    "filter_symmetric_5",
    "filter_symmetric_6",
    "filter_symmetric_7",
    "filter_symmetric_8",
];
pub const POSTFX_TECH_TYPE: u8 = 4;
pub const POSTFX_VERTEX_TYPE: u8 = 0;
pub const GLOW_SETUP_MATERIAL: &str = "glow_consistent_setup_color2";

pub const GLOW_APPLY_MATERIAL: &str = "glow_apply_bloom";
pub const GLOW_MATERIALS: &[&str] = &[GLOW_SETUP_MATERIAL, GLOW_APPLY_MATERIAL];

pub const WATER_MATERIALS: &[&str] = &[WATER_SHEETING_MATERIAL];

pub const BLOOD_MATERIALS: &[&str] = &["splatter_alt", "splatter_alt_sp"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PostFxAdmissionRefusal {
    MaterialMissing,
    SortedOrdinalMissing,
    RemapMissing { pointer_identity: u32 },
    RemapCycle { first_set: RuntimeTechniqueSetId },
    TechniqueSetOutOfRange { set: RuntimeTechniqueSetId },
    TechniqueNamespaceMismatch,
    TechniqueMissing,
    PassCount { actual: usize },
    Execute(MaterialRefusal),
    PortMissing { port: PortId },
    StateBitsMismatch { actual: [u32; 2] },
    AlphaTestEnabled,
    SamplerAbiMismatch,
    CodeSource(String),
}

pub fn postfx_material_location<'a>(
    catalog: &'a RuntimeMaterialCatalog,
    material_name: &str,
) -> Result<(&'a RuntimeMaterial, usize, &'a RuntimeTechnique), PostFxAdmissionRefusal> {
    let name = asset_core::AssetRef::bare_name(material_name);
    let material = catalog
        .parts()
        .materials
        .iter()
        .find(|material| material.name == name)
        .ok_or(PostFxAdmissionRefusal::MaterialMissing)?;
    let set = match material.remap {
        RemapResolution::SelfSet => material.local_technique_set,
        RemapResolution::Resolved(set) => set,
        RemapResolution::Missing { pointer_identity } => {
            return Err(PostFxAdmissionRefusal::RemapMissing { pointer_identity });
        }
        RemapResolution::Cycle { first_set } => {
            return Err(PostFxAdmissionRefusal::RemapCycle { first_set });
        }
    };
    let set_i = usize::try_from(set.0)
        .map_err(|_| PostFxAdmissionRefusal::TechniqueSetOutOfRange { set })?;
    let technique_set = catalog
        .parts()
        .technique_sets
        .get(set_i)
        .ok_or(PostFxAdmissionRefusal::TechniqueSetOutOfRange { set })?;
    if technique_set.namespace != material.namespace || !material.draw_rules.postfx_host_supported {
        return Err(PostFxAdmissionRefusal::TechniqueNamespaceMismatch);
    }
    let technique = technique_set
        .technique(TechType(POSTFX_TECH_TYPE))
        .ok_or(PostFxAdmissionRefusal::TechniqueMissing)?;
    if technique.passes.len() != 1 {
        return Err(PostFxAdmissionRefusal::PassCount {
            actual: technique.passes.len(),
        });
    }
    Ok((material, set_i, technique))
}

pub fn postfx_compile_location(
    catalog: &RuntimeMaterialCatalog,
    material_name: &str,
) -> Result<(usize, usize), PostFxAdmissionRefusal> {
    let (_, set_i, _) = postfx_material_location(catalog, material_name)?;
    Ok((set_i, 0))
}
