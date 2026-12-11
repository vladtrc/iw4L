//! Material-id indexed cooked storage-buffer rows. Texture and constant ranges
//! retain exact authored hashes, image IDs and literal bits.
use crate::runtime::{RemapResolution, RuntimeMaterialCatalog};
use asset_transport::cooked_bundle::{CookedBundle, CookedRows};

const KIND: &str = "gpu_materials";
const VERSION: u32 = 1;
const MISSING: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMaterial {
    pub material_id: u32,
    pub technique_set_id: u32,
    pub resolved_technique_set_id: u32,
    pub flags: u32,
    pub texture_start: u32,
    pub texture_count: u32,
    pub constant_start: u32,
    pub constant_count: u32,
    pub sort_key: u32,
    pub camera_region: u32,
    pub state_flags: u32,
    pub atlas: u32,
    pub uv_anim_bits: [u32; 4],
    pub falloff_parms_bits: [u32; 4],
    pub falloff_begin_bits: [u32; 4],
    pub falloff_end_bits: [u32; 4],
    pub env_map_parms_bits: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuTextureRef {
    pub name_hash: u32,
    pub image_id: u32,
    pub sampler_state: u32,
    pub semantic: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuMaterialConstant {
    pub name_hash: u32,
    pub _reserved: [u32; 3],
    pub value_bits: [u32; 4],
}
#[derive(Clone, Debug, Default)]
pub struct GpuMaterialTable {
    pub materials: CookedRows<GpuMaterial>,
    pub textures: CookedRows<GpuTextureRef>,
    pub constants: CookedRows<GpuMaterialConstant>,
}
impl GpuMaterialTable {
    fn open(key: &str, material_count: usize) -> Option<Self> {
        let bundle = CookedBundle::open_cached(KIND, key, VERSION)?;
        let table = Self {
            materials: CookedRows::from_section(&bundle, 1)?,
            textures: CookedRows::from_section(&bundle, 2)?,
            constants: CookedRows::from_section(&bundle, 3)?,
        };
        if table.materials.len() != material_count {
            return None;
        }
        let (mut texture_end, mut constant_end) = (0u32, 0u32);
        for (id, row) in table.materials.iter().enumerate() {
            if row.material_id as usize != id
                || row.texture_start != texture_end
                || row.constant_start != constant_end
            {
                return None;
            }
            texture_end = texture_end.checked_add(row.texture_count)?;
            constant_end = constant_end.checked_add(row.constant_count)?;
        }
        (texture_end as usize == table.textures.len()
            && constant_end as usize == table.constants.len())
        .then_some(table)
    }
    pub fn from_catalog(catalog: &RuntimeMaterialCatalog) -> Result<Self, String> {
        let source = &catalog.parts().materials;
        if source.is_empty() {
            return Ok(Self::default());
        }
        let key = catalog.parts().source_key.as_deref();
        if let Some(table) = key.and_then(|key| Self::open(key, source.len())) {
            return Ok(table);
        }
        if asset_transport::iwpack::selected_pack_active() {
            return Err("selected iwpack has no valid GPU material table; recook required".into());
        }
        let mut materials = Vec::with_capacity(source.len());
        let mut textures = Vec::new();
        let mut constants = Vec::new();
        for material in source {
            let texture_start =
                u32::try_from(textures.len()).expect("material texture table fits u32");
            let constant_start =
                u32::try_from(constants.len()).expect("material constant table fits u32");
            textures.extend(material.textures.iter().map(|&(name_hash, binding)| {
                let (image_id, sampler_state, semantic) =
                    binding.map_or((MISSING, 0, 0), |binding| {
                        (
                            binding.image.0,
                            u32::from(binding.sampler_state),
                            u32::from(binding.semantic),
                        )
                    });
                GpuTextureRef {
                    name_hash,
                    image_id,
                    sampler_state,
                    semantic,
                }
            }));
            constants.extend(material.constants.iter().map(|&(name_hash, value_bits)| {
                GpuMaterialConstant {
                    name_hash,
                    _reserved: [0; 3],
                    value_bits,
                }
            }));
            let resolved = match &material.remap {
                RemapResolution::SelfSet => material.local_technique_set.0,
                RemapResolution::Resolved(id) => id.0,
                _ => MISSING,
            };
            let flags = u32::from(material.unlit)
                | u32::from(material.shadow_only) << 1
                | u32::from(material.takes_model_lighting) << 2
                | u32::from(material.uses_model_lighting_const) << 3
                | u32::from(material.square_color_map) << 4;
            materials.push(GpuMaterial {
                material_id: u32::from(material.asset_id.0),
                technique_set_id: material.local_technique_set.0,
                resolved_technique_set_id: resolved,
                flags,
                texture_start,
                texture_count: u32::try_from(material.textures.len())
                    .expect("texture count fits u32"),
                constant_start,
                constant_count: u32::try_from(material.constants.len())
                    .expect("constant count fits u32"),
                sort_key: u32::from(material.sort_key),
                camera_region: u32::from(material.camera_region),
                state_flags: u32::from(material.state_flags),
                atlas: u32::from(material.texture_atlas[0])
                    | u32::from(material.texture_atlas[1]) << 8,
                uv_anim_bits: material.uv_anim_bits,
                falloff_parms_bits: material.falloff_parms_bits,
                falloff_begin_bits: material.falloff_begin_bits,
                falloff_end_bits: material.falloff_end_bits,
                env_map_parms_bits: material.env_map_parms_bits,
            });
        }
        if let Some(key) = key
            && CookedBundle::write_cached(
                KIND,
                key,
                VERSION,
                [
                    (1, bytemuck::cast_slice(&materials)),
                    (2, bytemuck::cast_slice(&textures)),
                    (3, bytemuck::cast_slice(&constants)),
                ],
            )
            .is_ok()
        {
            if let Some(table) = Self::open(key, source.len()) {
                return Ok(table);
            }
        }
        if asset_transport::iwpack::recording() {
            return Err("could not publish cooked GPU material table".into());
        }
        Ok(Self {
            materials: materials.into(),
            textures: textures.into(),
            constants: constants.into(),
        })
    }
}
