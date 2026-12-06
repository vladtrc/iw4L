pub mod command_context;
mod dlight_receivers;
pub mod dof;
pub mod film_vision_view;
pub mod fog;
pub mod frame_products;
pub(crate) mod list;
pub mod lit_draw_method;
pub mod material_admit;
pub mod material_compile;
pub mod material_exec;
pub mod material_runtime;
pub mod postfx_plan;
pub mod retained_list;
pub mod shader_wgsl;
pub mod spot_shadow_casters;
pub mod sun_effects;
pub mod sun_shadow;
mod sun_shadow_clip;
pub mod tess;
mod thermal_body;
pub mod water_sheeting;
mod wgsl_disk_cache;

pub use command_context::*;
pub use film_vision_view::*;
pub use frame_products::*;
pub use list::*;
pub use lit_draw_method::*;
pub use material_admit::MaterialProgramAdmit;
pub use material_compile::{MaterialProgramCompile, register_early_program_compiler};
pub use material_exec::*;
pub use material_runtime::*;
pub use postfx_plan::*;
pub use render_frame::{
    DEPTH_RANGE_BAND, GFX_DEPTH_RANGE_FULL, GFX_DEPTH_RANGE_SCENE, GFX_DEPTH_RANGE_VIEWMODEL,
    d3d_depth_range, depth_range_type_for_draw, depth_range_type_from_hack_flags,
    reverse_z_viewport_depth,
};
pub use retained_list::*;
pub use shader_wgsl::*;
pub use spot_shadow_casters::*;
pub use sun_effects::SunEffectsFrameInput;
pub(crate) use sun_effects::publish_sun_effects_frame;
pub use sun_shadow::*;
pub use tess::*;
pub use wgsl_disk_cache::{
    WGSL_CACHE_FORMAT, flush_and_release_pack as flush_wgsl_cache_pack, stats as wgsl_cache_stats,
};

pub(crate) use postfx_plan::{build_runtime_blood, build_runtime_postfx};

pub use render_frame::{
    TEXTURE_TABLE_2D_CAPACITY, TEXTURE_TABLE_3D_CAPACITY, TEXTURE_TABLE_CUBE_CAPACITY,
    TEXTURE_TABLE_SAMPLER_CAPACITY, WgpuBindLayoutEntry, WgpuBindingKind, WgpuLayoutRefusal,
    WgpuPassLayout, WgpuShaderVisibility, WgpuVertexAttribute, WgpuVertexBufferLayout,
    WgpuVertexFormat, derive_wgpu_pass_layout, texture_table_bind_entries,
};

pub use render_scene::image_handles::*;

pub use render_material::PassColorSpace;

pub use render_material::{SetupArm, TechType};

pub use render_material::{
    OpcodeSurfaceCoverage, SUPPORTED_OPCODE_SURFACE, Sm3Destination, Sm3Instruction,
    Sm3InstructionBody, Sm3IrError, Sm3LoweringRefusal, Sm3Opcode, Sm3ProgramIr, Sm3Register,
    Sm3RegisterFile, Sm3RelativeAddress, Sm3Source, Sm3SourceModifier, decode_sm3_program,
    measure_shader_surface_coverage, named_sm3_opcode_count, validate_supported_opcode_surface,
};

pub use render_material::{
    ConstantBinding, ConstantSource, PassAbiRefusal, PassProgramAbi, SamplerBinding, SamplerSource,
    SamplerTextureDimension, Semantic, VaryingBinding, VertexAttribute, VertexInputBinding,
    format_vertex_semantic,
};
