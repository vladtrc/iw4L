pub const SUN_SHADOW_CASTER_TECH: u8 = 3;
pub mod compiled_shader;
pub mod gpu_contract;
pub mod postfx_catalog;
mod program_registry;
pub mod shader_wgsl;
pub use compiled_shader::{CompiledPassWgsl, CompiledShaderVariant};
pub use gpu_contract::*;
pub use program_registry::{
    CookedProgramPort, ProgramRegistryError, RuntimeProgramPort, RuntimeProgramRegistry,
};
pub mod argument;
pub mod catalog;
pub mod code_sources;
pub mod execute;
pub mod pass_color_space;
pub mod prepared;
mod program_abi;
pub use program_abi::{
    LightingConstantBindings, MaterialAdapter, MaterialAdapters, PreparedMaterialProgram,
    PreparedProgramAbi, PreparedShaderProgram, ProgramAbiRefusal, ProgramLoweringError,
    ProgramPreparation, install_material_adapters, material_lighting_bindings, prepare_program_abi,
};
pub mod setup;
pub mod sm3;
pub mod sm3_abi;
pub mod state;
pub mod uber;
pub mod vertex_decl;
pub mod vertex_layout;

pub use argument::RuntimeArgumentBinding;
pub use catalog::{
    CatalogBuildError, MaterialAssetId, MaterialDrawRules, MaterialGenerationId,
    NativeMaterialDiagnostics, PortId, RemapResolution, RuntimeImageId, RuntimeMaterial,
    RuntimeMaterialBuild, RuntimeMaterialCatalog, RuntimePass, RuntimeProgramIdentity,
    RuntimeShaderPair, RuntimeShaderProgram, RuntimeShaderProgramId, RuntimeSortedMaterialTable,
    RuntimeTechnique, RuntimeTechniqueSet, RuntimeTechniqueSetId, RuntimeTextureBinding,
    SortedMaterialOrdinal, SourceTechniqueSelection, TECHNIQUE_SLOT_COUNT,
    TechniqueSelectionPolicy, sort_band, sort_pass_args,
};
pub use code_sources::{
    CodeSourceError, CodeSourceLookup, CompiledConstantOverlay, LayeredCodeSources,
    RuntimeCodeSources, compile_constant_overlay,
};
pub use execute::{
    ExecutablePass, ExecutablePassView, MaterialDrawKey, MaterialExecution, MaterialPassRows,
    MaterialRefusal, MaterialVertexType, PackedCodeConstantLane, PackedCodeConstants,
    PackedCodeSamplerLane, PackedCodeSamplers, add_surf_has_technique, draw_binds_code_texture,
    draw_code_sampler_mask, execute_material, hash_packed_code_lanes, prepared_draw_technique,
    prepared_material_rows, rebind_stable_material, resolve_material_technique,
    resolve_sorted_material,
};
pub use pass_color_space::PassColorSpace;
pub use prepared::{
    AdmittedPortFacts, ExecutableArgumentBinding, PackedCodeArg, PackedLocalBanks,
    PackedLocalSamplerLane, PackedLocalSamplers, PreparedArgBelts, PreparedArgSlice,
    PreparedMaterial, PreparedMaterialTable, PreparedPass, PreparedTechnique, pack_local_banks,
    pack_local_samplers,
};
pub use setup::TechType;
pub use sm3::{
    MATERIAL_ALPHA_TESTS, SUPPORTED_OPCODE_SURFACE, Sm3Destination, Sm3Instruction,
    Sm3InstructionBody, Sm3IrError, Sm3LoweringRefusal, Sm3Opcode, Sm3ProgramIr, Sm3Register,
    Sm3RegisterFile, Sm3RelativeAddress, Sm3Source, Sm3SourceModifier, alpha_test_fragment_entry,
    decode_sm3_program, validate_supported_opcode_surface,
};
pub use sm3_abi::{
    ConstantBinding, ConstantSource, PassAbiRefusal, PassProgramAbi, SamplerBinding, SamplerSource,
    SamplerTextureDimension, Semantic, VaryingBinding, VertexAttribute, VertexInputBinding,
    format_vertex_semantic,
};
pub use vertex_decl::RuntimeVertexDecl;
pub use vertex_layout::{IW4_VERTEX_LAYOUT, VertexLayout, WORLD_LAYER_HOST_STRIDE};

pub use state::{CompiledPassState, UnsupportedStateFields, compile_packed_state};

mod sm3_adapter;
pub use sm3_adapter::Sm3MaterialAdapter;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum RuntimeShaderStage {
    Vertex,
    Pixel,
}
