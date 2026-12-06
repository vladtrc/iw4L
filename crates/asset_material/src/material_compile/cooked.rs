//! Cached native material table. The authored corpus supplies source identities
//! and shared shader bytecode; sorting and pass/argument lowering are persisted.
use crate::MaterialDefinitions;
use asset_transport::cooked_bundle::CookedBundle;
use bincode::Options;
use render_material::{
    NativeMaterialDiagnostics, RuntimeMaterial, RuntimeMaterialBuild, RuntimeMaterialCatalog,
    RuntimeShaderProgram, RuntimeShaderProgramId, RuntimeShaderStage, RuntimeSortedMaterialTable,
    RuntimeTechniqueSet, RuntimeVertexDecl,
};
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

const KIND: &str = "material_table";
// Bump when native material compiler semantics or serialized types change.
const VERSION: u32 = 1;
const MAX_TABLE_BYTES: u64 = 256 * 1024 * 1024;

struct Fingerprint(blake3::Hasher);
impl Hasher for Fingerprint {
    fn finish(&self) -> u64 {
        u64::from_le_bytes(
            self.0.clone().finalize().as_bytes()[..8]
                .try_into()
                .unwrap(),
        )
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

pub(super) fn key(source: &MaterialDefinitions, shader_hashes: &[u64]) -> String {
    let mut hash = Fingerprint(blake3::Hasher::new());
    VERSION.hash(&mut hash);
    source.technique_set_facts().hash(&mut hash);
    source.vertex_decls.hash(&mut hash);
    shader_hashes.hash(&mut hash);
    source.shaders.len().hash(&mut hash);
    for shader in &source.shaders {
        shader.namespace.hash(&mut hash);
        shader.name.hash(&mut hash);
        shader.kind.hash(&mut hash);
        shader.program.as_slice().hash(&mut hash);
    }
    source.materials.len().hash(&mut hash);
    for row in &source.materials {
        row.name.hash(&mut hash);
        row.namespace.hash(&mut hash);
        row.technique_set.hash(&mut hash);
        row.draw_surf.hash(&mut hash);
        row.sort_key.hash(&mut hash);
        row.info_game_flags.hash(&mut hash);
        row.texture_atlas.hash(&mut hash);
        row.surface_type_bits.hash(&mut hash);
        row.layered_surface_types.hash(&mut hash);
        row.state_flags.hash(&mut hash);
        row.camera_region.hash(&mut hash);
        row.state_bits.hash(&mut hash);
        row.state_bits_entry.hash(&mut hash);
        row.native_state_bits_entry.hash(&mut hash);
        row.technique_table.hash(&mut hash);
        row.route.hash(&mut hash);
        row.textures.hash(&mut hash);
        row.constants.len().hash(&mut hash);
        for constant in &row.constants {
            constant.name_hash.hash(&mut hash);
            constant.name.hash(&mut hash);
            constant.literal.map(f32::to_bits).hash(&mut hash);
        }
        row.zone.hash(&mut hash);
    }
    source.argument_gaps.hash(&mut hash);
    source.sort_leftover_zones.hash(&mut hash);
    hash.0.finalize().to_hex().to_string()
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct CookedMaterialTable {
    pub materials: Vec<RuntimeMaterial>,
    pub technique_sets: Vec<RuntimeTechniqueSet>,
    pub vertex_decl_ids: Vec<u32>,
    pub sorted_materials: RuntimeSortedMaterialTable,
    pub native_diagnostics: BTreeMap<asset_core::FamilyId, NativeMaterialDiagnostics>,
    pub sorted_first_skip: Option<String>,
    pub skip_tech: Option<String>,
    pub skip_cause: Option<String>,
    pub leftover_unknown_n: u32,
}

fn codec() -> impl Options {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(MAX_TABLE_BYTES)
        .reject_trailing_bytes()
}

impl CookedMaterialTable {
    pub(super) fn load(key: &str, source: &MaterialDefinitions) -> Option<Self> {
        let bundle = CookedBundle::open_cached(KIND, key, VERSION)?;
        let bytes = bundle.section(0)?;
        if bytes.len() as u64 > MAX_TABLE_BYTES {
            return None;
        }
        let table: Self = codec().deserialize(bytes).ok()?;
        if table.materials.len() != source.materials.len()
            || table.technique_sets.len() != source.technique_set_facts().len()
            || table
                .vertex_decl_ids
                .iter()
                .any(|&id| id as usize >= source.vertex_decls.len())
        {
            return None;
        }
        Some(table)
    }

    pub(super) fn store(&self, key: &str) {
        if let Ok(bytes) = codec().serialize(self) {
            if let Err(error) =
                CookedBundle::write_cached(KIND, key, VERSION, [(0, bytes.as_slice())])
            {
                diag::warn!(Zone, "material table cache store: {error}");
            }
        }
    }

    pub(super) fn publish(
        self,
        source: &MaterialDefinitions,
        shader_hashes: &[u64],
    ) -> RuntimeMaterialCatalog {
        let mut material_indices_by_name = BTreeMap::new();
        for (index, material) in self.materials.iter().enumerate() {
            material_indices_by_name
                .entry(material.name.clone())
                .or_insert(index);
        }
        let material_indices_by_key = self
            .materials
            .iter()
            .enumerate()
            .map(|(index, material)| {
                (
                    asset_core::MaterialKey {
                        namespace: material.namespace,
                        name: material.name.clone(),
                    },
                    index,
                )
            })
            .collect();
        let shader_programs = source
            .shaders
            .iter()
            .enumerate()
            .map(|(asset_slot, shader)| {
                let stage = if shader.is_vertex() {
                    RuntimeShaderStage::Vertex
                } else if shader.is_pixel() {
                    RuntimeShaderStage::Pixel
                } else {
                    panic!(
                        "invalid shader asset type {:?} at {asset_slot}",
                        shader.kind
                    );
                };
                if shader.program.is_empty() {
                    return None;
                }
                Some(RuntimeShaderProgram::new(
                    RuntimeShaderProgramId {
                        asset_slot: u32::try_from(asset_slot).expect("shader asset slot"),
                        program_hash: shader_hashes[asset_slot],
                    },
                    stage,
                    shader.name.to_string(),
                    shader.program.clone(),
                ))
            })
            .collect();
        let vertex_decls = self
            .vertex_decl_ids
            .into_iter()
            .map(|id| {
                let authored = &source.vertex_decls[id as usize];
                (
                    id,
                    RuntimeVertexDecl {
                        layout: authored.layout,
                        name: authored.name.to_string(),
                        stream_count: authored.stream_count,
                        has_optional_source: authored.has_optional_source,
                        routing: authored.routing,
                    },
                )
            })
            .collect();
        RuntimeMaterialBuild {
            materials: self.materials,
            material_indices_by_name: material_indices_by_name.into_iter().collect(),
            material_indices_by_key,
            technique_sets: self.technique_sets,
            shader_programs,
            vertex_decls,
            sorted_materials: self.sorted_materials,
            native_diagnostics: self.native_diagnostics,
            sorted_first_skip: self.sorted_first_skip,
            skip_tech: self.skip_tech,
            skip_cause: self.skip_cause,
            leftover_unknown_n: self.leftover_unknown_n,
        }
        .publish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_material::{RuntimeTechnique, TECHNIQUE_SLOT_COUNT, TechType};

    #[test]
    fn compiled_technique_table_roundtrip() {
        let mut slots = vec![None; TECHNIQUE_SLOT_COUNT];
        slots[39] = Some(RuntimeTechnique {
            source_selection: None,
            flags: 23,
            passes: vec![],
        });
        let source = MaterialDefinitions::default();
        let table = CookedMaterialTable {
            materials: vec![],
            technique_sets: vec![RuntimeTechniqueSet::new(slots).unwrap()],
            vertex_decl_ids: vec![],
            sorted_materials: RuntimeSortedMaterialTable::Missing,
            native_diagnostics: BTreeMap::new(),
            sorted_first_skip: None,
            skip_tech: None,
            skip_cause: None,
            leftover_unknown_n: 0,
        };
        let bytes = codec().serialize(&table).unwrap();
        let decoded: CookedMaterialTable = codec().deserialize(&bytes).unwrap();
        let a = table.publish(&source, &[]);
        let b = decoded.publish(&source, &[]);
        assert_eq!(a.parts(), b.parts());
        assert_eq!(
            b.parts().technique_sets[0]
                .technique(TechType(39))
                .unwrap()
                .flags,
            23
        );
        assert!(
            b.parts().technique_sets[0]
                .technique(TechType(38))
                .is_none()
        );
        assert!(
            codec()
                .deserialize::<CookedMaterialTable>(&bytes[..bytes.len() - 1])
                .is_err()
        );
    }
}
