use frame::collections::HashMap;

use super::TechType;

pub use render_gpu::contracts::{
    SurfaceLightmapId, SurfaceReflectionProbeId, SurfaceSamplerInputs, TextureBindIdentity,
};
pub use asset_material::runtime::{
    AdmittedPortFacts, CatalogBuildError, CodeSourceError, CodeSourceLookup,
    ExecutableArgumentBinding, ExecutablePass, ExecutablePassView, LayeredCodeSources,
    MaterialAssetId, MaterialExecution, MaterialGenerationId, MaterialRefusal, PackedCodeArg,
    PackedCodeConstantLane, PackedCodeConstants, PackedCodeSamplerLane, PackedCodeSamplers,
    PackedLocalBanks, PackedLocalSamplerLane, PackedLocalSamplers, PortId, PreparedArgBelts,
    PreparedArgSlice, PreparedMaterial, PreparedMaterialTable, PreparedPass,
    PreparedTechnique, RemapResolution, RuntimeArgumentBinding, RuntimeCodeSources, RuntimeImageId,
    RuntimeMaterial, RuntimeMaterialCatalog, RuntimePass, RuntimeProgramIdentity,
    RuntimeShaderPair, RuntimeShaderProgram, RuntimeShaderProgramId, RuntimeShaderStage,
    RuntimeSortedMaterialTable, RuntimeTechnique, RuntimeTechniqueSet, RuntimeTechniqueSetId,
    RuntimeTextureBinding, RuntimeVertexDecl, SortedMaterialOrdinal, MaterialPassRows,
    TECHNIQUE_SLOT_COUNT, add_surf_has_technique,
    draw_binds_code_texture, draw_code_sampler_mask, execute_material, pack_local_banks,
    pack_local_samplers, prepared_draw_technique, rebind_stable_material,
    resolve_material_technique, resolve_sorted_material, sort_pass_args,
};

pub use crate::scene::runtime_cull_face;

type MaterialPassIdentityMap = HashMap<
    (
        RuntimeShaderPair,
        u8,
        u8,
        asset_material::runtime::PassColorSpace,
        bool,
        bool,
        Vec<RuntimeArgumentBinding>,
    ),
    usize,
>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeProgramPort {
    id: PortId,
    pair: RuntimeShaderPair,
    custom_sampler_flags: u8,
    t5_custom_sampler_flags: u8,
    arguments: Vec<RuntimeArgumentBinding>,
    color_space: super::PassColorSpace,
    hardware_shadow_compare: bool,
    abi: std::sync::Arc<super::PassProgramAbi>,
    module: std::sync::Arc<super::shader_wgsl::ValidatedPassWgsl>,
    clipped: [Option<render_gpu::contracts::CompiledShaderVariant>; 2],
    wgpu_layout: std::sync::Arc<super::WgpuPassLayout>,
    uber_class: Option<asset_material::runtime::uber::UberClass>,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct CookedProgramPort {
    abi: asset_material::runtime::sm3_abi::CookedPassAbi,
    module: std::sync::Arc<super::shader_wgsl::ValidatedPassWgsl>,
    clipped: [Option<render_gpu::contracts::CompiledShaderVariant>; 2],
    uber_class: Option<asset_material::runtime::uber::UberClass>,
}

impl CookedProgramPort {
    pub(crate) fn capture(port: &RuntimeProgramPort) -> Self {
        Self {
            abi: asset_material::runtime::sm3_abi::CookedPassAbi::capture(&port.abi),
            module: port.module.clone(),
            clipped: port.clipped.clone(),
            uber_class: port.uber_class,
        }
    }

    pub(crate) fn restore(
        self,
        catalog: &std::sync::Arc<RuntimeMaterialCatalog>,
        pass: &RuntimePass,
        vertex_type: u8,
    ) -> Option<RuntimeProgramPort> {
        if self.abi.vertex_type != vertex_type {
            return None;
        }
        let id = PortId::from_pass(pass, vertex_type)?;
        let pair = pass.shader_pair?;
        let layout = catalog.vertex_decl(pair.vertex_decl_slot)?.layout;
        let abi = self.abi.restore(layout);
        let wgpu_layout = if let Some(class) = self.uber_class {
            render_gpu::contracts::uber_wgpu_pass_layout(class)
        } else {
            super::derive_wgpu_pass_layout(&abi).ok()?
        };
        Some(RuntimeProgramPort {
            id, pair,
            custom_sampler_flags: pass.custom_sampler_flags,
            t5_custom_sampler_flags: pass.t5_custom_sampler_flags,
            arguments: pass.arguments.clone(),
            color_space: pass.color_space,
            hardware_shadow_compare: pass.hardware_shadow_compare,
            abi: std::sync::Arc::new(abi),
            module: self.module,
            clipped: self.clipped,
            wgpu_layout: std::sync::Arc::new(wgpu_layout),
            uber_class: self.uber_class,
        })
    }
}

impl RuntimeProgramPort {
    pub fn compile(
        catalog: &std::sync::Arc<RuntimeMaterialCatalog>,
        pass: &RuntimePass,
        vertex_type: u8,
    ) -> Result<Self, ProgramRegistryError> {
        let prepared = asset_material::runtime::prepare_program_abi(catalog, pass, vertex_type)
            .map_err(ProgramRegistryError::Preparation)?;
        let id = prepared.id();
        let pair = prepared.pair();
        let (vertex_name, pixel_name) = prepared.names();
        let (abi, programs) = prepared.into_programs();
        let uber_class =
            asset_material::runtime::uber::classify_uber_class(vertex_name, pixel_name, vertex_type, &abi);
        let (module, wgpu_layout) = if let Some(class) = uber_class {
            let module = std::sync::Arc::new(render_gpu::contracts::CompiledPassWgsl::from_native(
                asset_material::runtime::uber::uber_pass_wgsl(class)));
            let layout = render_gpu::contracts::uber_wgpu_pass_layout(class);
            (module, layout)
        } else {
            let module = programs.lower(&abi).map_err(ProgramRegistryError::Lowering)?;
            super::shader_wgsl::validate_wgsl(&module.source)
                .map_err(ProgramRegistryError::Wgsl)?;
            let module = render_gpu::contracts::CompiledPassWgsl::from_native(std::sync::Arc::new(module));
            let wgpu_layout =
                super::derive_wgpu_pass_layout(&abi).map_err(ProgramRegistryError::WgpuLayout)?;
            (std::sync::Arc::new(module), wgpu_layout)
        };
        let clipped = [
            d3d9_sm3::ExitClipMode::ClipDistance,
            d3d9_sm3::ExitClipMode::FragmentDiscard,
        ].map(|mode| programs.lower_exit_clip(&abi, mode).ok()
            .filter(|module| super::shader_wgsl::validate_wgsl(&module.source).is_ok())
            .map(|module| render_gpu::contracts::CompiledShaderVariant::new(
                render_gpu::contracts::CompiledPassWgsl::from_native(std::sync::Arc::new(module)))));
        Ok(Self {
            id,
            pair,
            custom_sampler_flags: pass.custom_sampler_flags,
            t5_custom_sampler_flags: pass.t5_custom_sampler_flags,
            arguments: pass.arguments.clone(),
            color_space: pass.color_space,
            hardware_shadow_compare: pass.hardware_shadow_compare,
            abi: std::sync::Arc::new(abi),
            module,
            clipped,
            wgpu_layout: std::sync::Arc::new(wgpu_layout),
            uber_class,
        })
    }

    pub fn id(&self) -> PortId {
        self.id
    }

    pub fn accepts_pass(&self, pass: ExecutablePassView<'_>) -> bool {
        pass.port == self.id && pass.port.matches_shader_pair(pass.shader_pair)
    }

    pub fn pair(&self) -> RuntimeShaderPair {
        self.pair
    }

    pub fn abi(&self) -> &super::PassProgramAbi {
        &self.abi
    }

    pub fn shared_abi(&self) -> std::sync::Arc<super::PassProgramAbi> {
        std::sync::Arc::clone(&self.abi)
    }

    pub fn shared_layout(&self) -> std::sync::Arc<super::WgpuPassLayout> {
        std::sync::Arc::clone(&self.wgpu_layout)
    }

    pub fn same_admission_identity(&self, other: &Self) -> bool {
        same_shader_pair_content(self.pair, other.pair)
            && self.abi == other.abi
            && self.module.source() == other.module.source()
            && self.clipped == other.clipped
            && self.custom_sampler_flags == other.custom_sampler_flags
            && self.t5_custom_sampler_flags == other.t5_custom_sampler_flags
            && self.arguments == other.arguments
            && self.color_space == other.color_space
            && self.hardware_shadow_compare == other.hardware_shadow_compare
            && self.abi.vertex_type == other.abi.vertex_type
    }

    pub fn clipped_modules(&self) -> [Option<render_gpu::contracts::CompiledShaderVariant>; 2] {
        self.clipped.clone()
    }

    pub fn shared_module(&self) -> std::sync::Arc<super::shader_wgsl::ValidatedPassWgsl> {
        std::sync::Arc::clone(&self.module)
    }

    pub fn module(&self) -> &super::shader_wgsl::ValidatedPassWgsl {
        &self.module
    }

    pub fn wgpu_layout(&self) -> &super::WgpuPassLayout {
        &self.wgpu_layout
    }

    pub fn uber_class(&self) -> Option<asset_material::runtime::uber::UberClass> {
        self.uber_class
    }

    pub fn admitted_facts(&self) -> AdmittedPortFacts {
        if self.uber_class.is_some() {
            let vlen = self
                .abi
                .vertex_constants
                .iter()
                .map(|c| usize::from(c.register) + 1)
                .max()
                .unwrap_or(0)
                .max(asset_material::runtime::uber::UBER_VERTEX_CONST_LEN);
            let plen = self
                .abi
                .pixel_constants
                .iter()
                .map(|c| usize::from(c.register) + 1)
                .max()
                .unwrap_or(0)
                .max(asset_material::runtime::uber::UBER_PIXEL_CONST_LEN);
            return AdmittedPortFacts {
                id: self.id,
                vertex_constant_len: vlen,
                pixel_constant_len: plen,
            };
        }
        AdmittedPortFacts {
            id: self.id,
            vertex_constant_len: self.module.vertex_constant_len,
            pixel_constant_len: self.module.pixel_constant_len,
        }
    }

    pub fn matches(&self, pass: &RuntimePass, vertex_type: u8) -> bool {
        pass.shader_pair
            .is_some_and(|pair| same_shader_pair_content(pair, self.pair))
            && pass.custom_sampler_flags == self.custom_sampler_flags
            && pass.t5_custom_sampler_flags == self.t5_custom_sampler_flags
            && pass.arguments == self.arguments
            && pass.color_space == self.color_space
            && pass.hardware_shadow_compare == self.hardware_shadow_compare
            && pass.depth_to_colour == self.abi.depth_to_colour
            && self.abi.vertex_type == vertex_type
    }
}

fn same_shader_pair_content(a: RuntimeShaderPair, b: RuntimeShaderPair) -> bool {
    a.vertex.program_hash == b.vertex.program_hash
        && a.pixel.program_hash == b.pixel.program_hash
        && a.vertex_decl_slot == b.vertex_decl_slot
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuntimeProgramRegistry {
    ports: Vec<RuntimeProgramPort>,
    by_id: HashMap<PortId, usize>,
}

impl RuntimeProgramRegistry {
    pub fn catalog_unique_pass_indices_in(
        catalog: &RuntimeMaterialCatalog,
        tech_type: TechType,
        only_sets: Option<&std::collections::HashSet<usize>>,
    ) -> Vec<(usize, usize)> {
        let mut indices = Vec::<(usize, usize)>::new();
        let mut seen: MaterialPassIdentityMap = HashMap::default();
        for (set_i, set) in catalog.parts().technique_sets.iter().enumerate() {
            if only_sets.is_some_and(|sets| !sets.contains(&set_i)) {
                continue;
            }
            let Some(technique) = set.technique(tech_type) else {
                continue;
            };
            for (pass_i, pass) in technique.passes.iter().enumerate() {
                let Some(pair) = pass.shader_pair else {
                    continue;
                };
                let key = (
                    pair,
                    pass.custom_sampler_flags,
                    pass.t5_custom_sampler_flags,
                    pass.color_space,
                    pass.hardware_shadow_compare,
                    pass.depth_to_colour,
                    pass.arguments.clone(),
                );
                if seen.contains_key(&key) {
                    continue;
                }
                seen.insert(key, indices.len());
                indices.push((set_i, pass_i));
            }
        }
        indices
    }

    pub fn catalog_pass(
        catalog: &RuntimeMaterialCatalog,
        tech_type: TechType,
        set_i: usize,
        pass_i: usize,
    ) -> Option<&RuntimePass> {
        catalog
            .parts()
            .technique_sets
            .get(set_i)?
            .technique(tech_type)?
            .passes
            .get(pass_i)
    }

    pub fn from_ports(mut admitted: Vec<RuntimeProgramPort>) -> Result<Self, ProgramRegistryError> {
        let mut by_id: HashMap<PortId, usize> =
            HashMap::with_capacity_and_hasher(admitted.len(), frame::collections::StableHasher);
        for (index, port) in admitted.iter().enumerate() {
            if let Some(&existing) = by_id.get(&port.id) {
                let other = &admitted[existing];
                if other.same_admission_identity(port) {
                    return Err(ProgramRegistryError::DuplicatePort { pair: port.pair });
                }
                return Err(ProgramRegistryError::PortIdCollision {
                    pair: port.pair,
                    other: other.pair,
                });
            }
            by_id.insert(port.id, index);
        }
        // Different material ABIs can emit exactly the same module. Keep
        // one copy for future pipeline variants, comparing full content
        // (not just the hash) before sharing.
        let mut modules = std::collections::HashMap::<u64, Vec<_>>::new();
        let mut shared_bytes = 0usize;
        let mut shared_ports = 0usize;
        for module in admitted.iter_mut().map(|port| &mut port.module) {
            // Restored sources already share the immutable pack mapping.
            if module.is_mapped() { continue; }
            use std::hash::{Hash, Hasher};
            let mut hash = std::collections::hash_map::DefaultHasher::new();
            module.source().hash(&mut hash);
            let candidates = modules.entry(hash.finish()).or_default();
            if let Some(shared) = candidates.iter().find(|shared| std::sync::Arc::as_ref(shared) == module.as_ref()) {
                shared_bytes += module.source().len();
                shared_ports += 1;
                *module = std::sync::Arc::clone(shared);
            } else {
                candidates.push(std::sync::Arc::clone(module));
            }
        }
        diag::info!(
            World,
            "material admission: shared {shared_ports} duplicate WGSL modules ({shared_bytes} bytes)"
        );
        Ok(Self {
            ports: admitted,
            by_id,
        })
    }

    pub fn ports(&self) -> &[RuntimeProgramPort] {
        &self.ports
    }

    pub fn get(&self, id: PortId) -> Option<&RuntimeProgramPort> {
        self.by_id.get(&id).map(|&index| &self.ports[index])
    }

    pub fn port_for(&self, pass: &RuntimePass, vertex_type: u8) -> Option<&RuntimeProgramPort> {
        let id = PortId::from_pass(pass, vertex_type)?;
        let port = self.get(id)?;
        debug_assert!(
            port.matches(pass, vertex_type),
            "PortId collision: same name, different admission identity"
        );
        port.matches(pass, vertex_type).then_some(port)
    }
}

impl ProgramRegistryError {
    pub fn census_key(&self) -> String {
        match self {
            Self::Preparation(refusal) => refusal.census_key(),
            Self::Wgsl(error) => error.census_key(),
            Self::Lowering(error) => error.census_key.clone(),
            other => {
                let text = format!("{other:?}");
                text.split(['{', '('])
                    .next()
                    .unwrap_or(&text)
                    .trim()
                    .to_owned()
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProgramRegistryError {
    Preparation(asset_material::runtime::ProgramAbiRefusal),
    Lowering(asset_material::runtime::ProgramLoweringError),
    Wgsl(super::shader_wgsl::WgslValidationError),
    WgpuLayout(super::WgpuLayoutRefusal),
    DuplicatePort {
        pair: RuntimeShaderPair,
    },

    PortIdCollision {
        pair: RuntimeShaderPair,
        other: RuntimeShaderPair,
    },
    ExactIdentityMissing {
        identity: RuntimeProgramIdentity,
    },
    AmbiguousExactIdentity {
        identity: RuntimeProgramIdentity,
        variants: usize,
    },
}
