use std::sync::Arc;

use crate::runtime::catalog::{
    MaterialAssetId, PortId, RemapResolution, RuntimeMaterial, RuntimeMaterialCatalog, RuntimePass,
    RuntimeShaderPair, RuntimeTextureBinding, TECHNIQUE_SLOT_COUNT,
};
use crate::runtime::{RuntimeArgumentBinding, RuntimeShaderStage, TechType};

const VERTEX_TYPE_COUNT: usize = asset_iw4::vertex_decl::VERTEX_TYPE_COUNT;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AdmittedPortFacts {
    pub id: PortId,
    pub vertex_constant_len: usize,
    pub pixel_constant_len: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PackedCodeArg {
    Constant {
        stage: RuntimeShaderStage,
        destination: u16,
        index: u16,
        first_row: u8,
        row_count: u8,
    },
    Sampler {
        destination: u16,
        index: u32,
    },
    Unknown {
        argument_type: u16,
    },
}

type LocalConstant = (RuntimeShaderStage, u16, [u32; 4]);

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PackedLocalBanks {
    pub vertex: Vec<[u32; 4]>,
    pub pixel: Vec<[u32; 4]>,
    pub written_vertex: Vec<bool>,
    pub written_pixel: Vec<bool>,
}

fn pack_local_banks(
    vertex_len: usize,
    pixel_len: usize,
    constants: &[LocalConstant],
) -> Option<PackedLocalBanks> {
    let mut vertex = vec![[0u32; 4]; vertex_len];
    let mut pixel = vec![[0u32; 4]; pixel_len];
    let mut written_vertex = vec![false; vertex_len];
    let mut written_pixel = vec![false; pixel_len];
    for &(stage, destination, words) in constants {
        let (bank, written) = match stage {
            RuntimeShaderStage::Vertex => (&mut vertex, &mut written_vertex),
            RuntimeShaderStage::Pixel => (&mut pixel, &mut written_pixel),
        };
        let index = usize::from(destination);
        *bank.get_mut(index)? = words;
        written[index] = true;
    }
    Some(PackedLocalBanks {
        vertex,
        pixel,
        written_vertex,
        written_pixel,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PackedLocalSamplerLane {
    pub register: u16,
    pub name_hash: u32,
    pub texture: RuntimeTextureBinding,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PackedLocalSamplers {
    pub id: u64,
    pub lanes: Vec<PackedLocalSamplerLane>,
}

impl Default for PackedLocalSamplers {
    fn default() -> Self {
        Self {
            id: hash_packed_local_lanes(&[]),
            lanes: Vec::new(),
        }
    }
}

impl PackedLocalSamplers {
    pub fn texture(&self, register: u16, name_hash: u32) -> Option<RuntimeTextureBinding> {
        self.lanes
            .iter()
            .find(|lane| lane.register == register && lane.name_hash == name_hash)
            .map(|lane| lane.texture)
    }
}

fn hash_packed_local_lanes(lanes: &[PackedLocalSamplerLane]) -> u64 {
    let mut hash = crate::runtime::catalog::fnv1a64(&(lanes.len() as u64).to_le_bytes());
    for lane in lanes {
        hash = crate::runtime::catalog::fnv1a64_more(hash, &lane.register.to_le_bytes());
        hash = crate::runtime::catalog::fnv1a64_more(hash, &lane.name_hash.to_le_bytes());
        hash = crate::runtime::catalog::fnv1a64_more(hash, &lane.texture.image.0.to_le_bytes());
        hash = crate::runtime::catalog::fnv1a64_more(
            hash,
            &[lane.texture.sampler_state, lane.texture.semantic],
        );
    }
    hash
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedPass {
    pub port: Arc<[Option<PortId>; VERTEX_TYPE_COUNT]>,

    pub shader_pair: Option<RuntimeShaderPair>,
    pub state: crate::runtime::CompiledPassState,

    pub code: Option<Arc<Vec<PackedCodeArg>>>,
    pub local_banks: Arc<BankRow>,

    pub local_samplers: Option<Arc<PackedLocalSamplers>>,
}

fn pack_code_args(args: &[RuntimeArgumentBinding], local_count: usize) -> Vec<PackedCodeArg> {
    // Execute stable, per-primitive and per-object arguments in that order.
    args[local_count..]
        .iter()
        .chain(&args[..local_count])
        .filter_map(|argument| match argument {
            RuntimeArgumentBinding::CodeConstant {
                stage,
                destination,
                index,
                first_row,
                row_count,
            } => Some(PackedCodeArg::Constant {
                stage: *stage,
                destination: *destination,
                index: *index,
                first_row: *first_row,
                row_count: *row_count,
            }),
            RuntimeArgumentBinding::CodeTexture { destination, index } => {
                Some(PackedCodeArg::Sampler {
                    destination: *destination,
                    index: *index,
                })
            }
            RuntimeArgumentBinding::Unknown { argument_type, .. } => Some(PackedCodeArg::Unknown {
                argument_type: *argument_type,
            }),
            RuntimeArgumentBinding::MaterialTexture { .. }
            | RuntimeArgumentBinding::MaterialConstant { .. }
            | RuntimeArgumentBinding::LiteralConstant { .. } => None,
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedTechnique {
    pub source_selection: Option<crate::runtime::SourceTechniqueSelection>,
    pub flags: u16,
    pub passes: Arc<[PreparedPass]>,

    pub code_sampler_mask: u64,
    pub code_constant_mask: u128,
    pub(crate) admitted_vertices: u16,
    pub(crate) world_vertex_type: u8,
    pub(crate) authored_world_vertex_type: u8,
}

impl PreparedTechnique {
    pub fn binds_code_texture(&self, index: u32) -> bool {
        if index < 64 {
            self.code_sampler_mask & (1u64 << index) != 0
        } else {
            self.passes.iter().any(|pass| {
                pass.code.as_ref().is_some_and(|code| {
                    code.iter().any(|arg| {
                    matches!(arg, PackedCodeArg::Sampler { index: slot, .. } if *slot == index)
                })
                })
            })
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreparedMaterial {
    tech: crate::runtime::catalog::TechniqueRows<PreparedTechnique>,
}

impl PreparedMaterial {
    pub fn technique(&self, ty: TechType) -> Option<&PreparedTechnique> {
        self.tech.get(ty)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PreparedMaterialTable {
    generation_id: crate::runtime::MaterialGenerationId,
    materials: Vec<PreparedMaterial>,
}

impl PreparedMaterialTable {
    pub fn from_catalog(
        catalog: &RuntimeMaterialCatalog,
        admit: impl Fn(&RuntimePass, u8) -> Option<AdmittedPortFacts> + Sync,
    ) -> Self {
        use rayon::prelude::*;
        let raw = &catalog.parts().materials;
        let chunk_len = raw
            .len()
            .div_ceil((rayon::current_num_threads() * 4).max(1))
            .max(64);
        let materials: Vec<PreparedMaterial> = raw
            .par_chunks(chunk_len)
            .flat_map(|chunk| {
                let mut shared = SharedPacks::default();
                let mut local = Vec::with_capacity(chunk.len());
                for material in chunk {
                    local.push(prepare_one_material(
                        catalog,
                        &mut |pass, vt| admit(pass, vt),
                        &mut shared,
                        material,
                    ));
                }
                local
            })
            .collect();
        Self {
            generation_id: catalog.generation_id(),
            materials,
        }
    }

    pub fn generation_id(&self) -> crate::runtime::MaterialGenerationId {
        self.generation_id
    }

    pub fn material(&self, id: MaterialAssetId) -> Option<&PreparedMaterial> {
        self.materials.get(usize::from(id.0))
    }

    pub fn technique(
        &self,
        id: MaterialAssetId,
        tech_type: TechType,
    ) -> Option<&PreparedTechnique> {
        self.material(id)?.technique(tech_type)
    }

    pub fn port(
        &self,
        id: MaterialAssetId,
        tech_type: TechType,
        pass_index: u8,
        vertex_type: u8,
    ) -> Option<PortId> {
        self.technique(id, tech_type)?
            .passes
            .get(usize::from(pass_index))?
            .port
            .get(usize::from(vertex_type))
            .copied()
            .flatten()
    }

    pub fn passes_for_tech(
        &self,
        tech: TechType,
    ) -> impl Iterator<Item = (MaterialAssetId, &PreparedPass)> {
        self.materials
            .iter()
            .enumerate()
            .filter_map(move |(index, material)| {
                material
                    .technique(tech)
                    .map(|technique| (MaterialAssetId(index as u16), technique))
            })
            .flat_map(|(id, technique)| technique.passes.iter().map(move |pass| (id, pass)))
    }

    pub fn len(&self) -> usize {
        self.materials.len()
    }

    pub fn is_empty(&self) -> bool {
        self.materials.is_empty()
    }
}

type BankRow = [Option<Arc<PackedLocalBanks>>; VERTEX_TYPE_COUNT];

#[derive(Default)]
struct SharedPacks {
    banks: std::collections::HashSet<Arc<PackedLocalBanks>>,
    constants: std::collections::HashSet<Arc<Vec<LocalConstant>>>,
    code: std::collections::HashSet<Arc<Vec<PackedCodeArg>>>,
    constant_banks: std::collections::HashMap<(usize, usize, usize), Option<Arc<PackedLocalBanks>>>,
    samplers: std::collections::HashSet<Arc<PackedLocalSamplers>>,
    ports: std::collections::HashSet<Arc<[Option<PortId>; VERTEX_TYPE_COUNT]>>,
    bank_rows: std::collections::HashMap<[Option<usize>; VERTEX_TYPE_COUNT], Arc<BankRow>>,
}

fn intern<T: Eq + std::hash::Hash>(
    set: &mut std::collections::HashSet<Arc<T>>,
    value: T,
) -> Arc<T> {
    if let Some(shared) = set.get(&value) {
        return Arc::clone(shared);
    }
    let value = Arc::new(value);
    set.insert(Arc::clone(&value));
    value
}

impl SharedPacks {
    fn local_bank(
        &mut self,
        constants: &Arc<Vec<LocalConstant>>,
        vertex_len: usize,
        pixel_len: usize,
    ) -> Option<Arc<PackedLocalBanks>> {
        let key = (Arc::as_ptr(constants) as usize, vertex_len, pixel_len);
        if let Some(hit) = self.constant_banks.get(&key) {
            return hit.clone();
        }
        let bank = pack_local_banks(vertex_len, pixel_len, constants)
            .map(|bank| intern(&mut self.banks, bank));
        self.constant_banks.insert(key, bank.clone());
        bank
    }

    fn bank_row(&mut self, row: BankRow) -> Arc<BankRow> {
        let key =
            std::array::from_fn(|index| row[index].as_ref().map(|bank| Arc::as_ptr(bank) as usize));
        Arc::clone(self.bank_rows.entry(key).or_insert_with(|| Arc::new(row)))
    }
}

fn prepare_one_material(
    catalog: &RuntimeMaterialCatalog,
    admit: &mut impl FnMut(&RuntimePass, u8) -> Option<AdmittedPortFacts>,
    shared: &mut SharedPacks,
    material: &RuntimeMaterial,
) -> PreparedMaterial {
    let mut prepared = PreparedMaterial::default();
    let set_id = match material.remap {
        RemapResolution::SelfSet => material.local_technique_set,
        RemapResolution::Resolved(set) => set,
        RemapResolution::Missing { .. } | RemapResolution::Cycle { .. } => {
            return prepared;
        }
    };
    let Some(set) = catalog.parts().technique_sets.get(set_id.0 as usize) else {
        return prepared;
    };
    if set.namespace != material.namespace {
        return prepared;
    }
    let Some(entries) = material.state_bits_entry.as_ref() else {
        return prepared;
    };
    for slot in 0..TECHNIQUE_SLOT_COUNT {
        let tech_type = TechType(u8::try_from(slot).unwrap_or(u8::MAX));
        let Some(technique) = set.technique(tech_type) else {
            continue;
        };
        if technique.passes.is_empty() {
            continue;
        }
        let base_row = entries.get(slot).copied().unwrap_or(0xff);
        if base_row == 0xff
            || usize::from(base_row)
                .checked_add(technique.passes.len())
                .is_none_or(|end| end > material.pass_states.len())
        {
            continue;
        }
        let mut passes = Vec::with_capacity(technique.passes.len());
        for (pass_index, pass) in technique.passes.iter().enumerate() {
            let row = usize::from(base_row).saturating_add(pass_index);
            let state = material.pass_states[row];
            let mut port = [None; VERTEX_TYPE_COUNT];
            let mut bank_lens = [None; VERTEX_TYPE_COUNT];

            if pass.shader_pair.is_some() {
                for vertex_type in 0..VERTEX_TYPE_COUNT {
                    let vertex_type_u8 = u8::try_from(vertex_type).unwrap_or(u8::MAX);
                    if let Some(facts) = admit(pass, vertex_type_u8) {
                        port[vertex_type] = Some(facts.id);
                        bank_lens[vertex_type] =
                            Some((facts.vertex_constant_len, facts.pixel_constant_len));
                    }
                }
            }
            let prim = usize::from(pass.per_prim_arg_count);
            let split = prim + usize::from(pass.per_obj_arg_count);
            let mut local_banks = [const { None }; VERTEX_TYPE_COUNT];
            let mut local_samplers = None;
            let mut code = None;
            let args = &pass.arguments;
            if split + usize::from(pass.stable_arg_count) == args.len() {
                let mut constants = Vec::new();
                let mut lanes = Vec::new();
                for slice in [&args[..prim], &args[prim..split], &args[split..]] {
                    bind_locals(material, slice, &mut constants, &mut lanes);
                }
                let constants = intern(&mut shared.constants, constants);
                let samplers = PackedLocalSamplers {
                    id: hash_packed_local_lanes(&lanes),
                    lanes,
                };
                local_samplers = Some(intern(&mut shared.samplers, samplers));
                code = Some(intern(&mut shared.code, pack_code_args(args, split)));
                for (vertex_type, lens) in bank_lens.iter().copied().enumerate() {
                    let Some((vertex_len, pixel_len)) = lens else {
                        continue;
                    };
                    local_banks[vertex_type] = shared.local_bank(&constants, vertex_len, pixel_len);
                }
            }
            passes.push(PreparedPass {
                port: intern(&mut shared.ports, port),
                shader_pair: pass.shader_pair,
                state,
                code,
                local_banks: shared.bank_row(local_banks),
                local_samplers,
            });
        }
        if !passes.is_empty() {
            let (code_sampler_mask, code_constant_mask) = code_masks_from_passes(&passes);
            let admitted_vertices = if passes.len() > usize::from(u8::MAX) + 1 {
                0
            } else {
                passes.iter().fold(u16::MAX, |mask, pass| {
                    if pass.shader_pair.is_none()
                        || pass.code.is_none()
                        || pass.state.unsupported_host_fields().is_some()
                    {
                        return 0;
                    }
                    mask & pass
                        .port
                        .iter()
                        .enumerate()
                        .fold(0u16, |row, (vertex, port)| {
                            row | (u16::from(port.is_some()) << vertex)
                        })
                })
            };
            let authored_world_vertex_type = asset_iw4::vertex_decl::world_vert_decl_type(
                technique.flags,
                set.world_vert_format,
            );
            let world_vertex_type = if authored_world_vertex_type
                == asset_iw4::vertex_decl::WORLD_VERTEX_TYPE
                && crate::runtime::execute::technique_routes_optional_source(catalog, technique)
            {
                authored_world_vertex_type.saturating_add(1)
            } else {
                authored_world_vertex_type
            };
            prepared.tech.insert(
                slot,
                PreparedTechnique {
                    source_selection: technique.source_selection,
                    flags: technique.flags,
                    passes: passes.into(),
                    code_sampler_mask,
                    code_constant_mask,
                    admitted_vertices,
                    world_vertex_type,
                    authored_world_vertex_type,
                },
            );
        }
    }
    prepared
}

fn hashed_lookup<T: Copy>(table: &[(u32, T)], cursor: &mut usize, name_hash: u32) -> Option<T> {
    // Remapped code samplers can request hashes outside the authored walk order.
    if table.get(*cursor).is_none_or(|(hash, _)| *hash > name_hash) {
        *cursor = 0;
    }
    while *cursor < table.len() {
        let hash = table[*cursor].0;
        if hash == name_hash {
            return Some(table[*cursor].1);
        }
        if hash > name_hash {
            return None;
        }
        *cursor += 1;
    }
    None
}

fn bind_locals(
    material: &RuntimeMaterial,
    args: &[RuntimeArgumentBinding],
    constants: &mut Vec<LocalConstant>,
    lanes: &mut Vec<PackedLocalSamplerLane>,
) {
    use asset_iw4::size::mtl_arg::*;
    // The pixel constant walk starts over after this ordered prefix.
    // Unsorted trailing arguments still follow the authored fallback order.
    let mut split = 0;
    for ty in [
        MATERIAL_VERTEX_CONST,
        LITERAL_VERTEX_CONST,
        MATERIAL_PIXEL_SAMPLER,
        CODE_VERTEX_CONST,
        CODE_PIXEL_SAMPLER,
        CODE_PIXEL_CONST,
    ] {
        while args.get(split).is_some_and(|arg| arg.mtl_arg_type() == ty) {
            split += 1;
        }
    }
    let mut tex = 0;
    for slice in [&args[..split], &args[split..]] {
        let mut kst = 0;
        for arg in slice {
            match *arg {
                RuntimeArgumentBinding::MaterialTexture {
                    destination,
                    name_hash,
                } => {
                    if let Some(texture) =
                        hashed_lookup(&material.textures, &mut tex, name_hash).flatten()
                    {
                        lanes.push(PackedLocalSamplerLane {
                            register: destination,
                            name_hash,
                            texture,
                        });
                    }
                }
                RuntimeArgumentBinding::MaterialConstant {
                    stage,
                    destination,
                    name_hash,
                } => {
                    if let Some(words) = hashed_lookup(&material.constants, &mut kst, name_hash) {
                        constants.push((stage, destination, words));
                    }
                }
                RuntimeArgumentBinding::LiteralConstant {
                    stage,
                    destination,
                    words: Some(words),
                } => {
                    constants.push((stage, destination, words));
                }
                _ => {}
            }
        }
    }
}

fn code_masks_from_passes(passes: &[PreparedPass]) -> (u64, u128) {
    let mut samplers = 0u64;
    let mut constants = 0u128;
    for pass in passes {
        for arg in pass.code.as_deref().into_iter().flatten() {
            match *arg {
                PackedCodeArg::Sampler { index, .. } if index < 64 => samplers |= 1u64 << index,
                PackedCodeArg::Constant { index, .. } if index < 128 => constants |= 1u128 << index,
                _ => {}
            }
        }
    }
    (samplers, constants)
}
