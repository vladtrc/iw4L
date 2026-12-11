#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod abi;
pub mod bytecode;
pub mod decl;
pub mod ir;
pub mod state;
pub mod wgsl;

pub use abi::{
    AlphaTest, CompareFunc, ConstantBindingKind, ConstantSlot, DRAW_FLAG_SRGB_DECODE,
    DRAW_FLAG_SRGB_ENCODE, DRAW_FLAG_VIEWMODEL, DeclType, PassLoweringAbi, SamplerSlot,
    SamplerTextureDimension, Semantic, VaryingLink, VertexInput, is_structured_code_supported,
    missing_vertex_element,
};
pub use bytecode::{Opcode, ShaderStage, TokenError, TokenStream};
pub use ir::{
    SUPPORTED_OPCODE_SURFACE, Sm3Destination, Sm3Instruction, Sm3InstructionBody, Sm3IrError,
    Sm3LoweringRefusal, Sm3Opcode, Sm3ProgramIr, Sm3Register, Sm3RegisterFile, Sm3RelativeAddress,
    Sm3Source, Sm3SourceModifier, TEXLD_PROJECT, decode_sm3_program,
    validate_supported_opcode_surface,
};
pub use wgsl::{
    ExitClipMode, PASS_FRAGMENT_ENTRY, PASS_VERTEX_ENTRY, PassWgsl, SCENE_DRAWS_BINDING,
    SCENE_LIGHTS_BINDING, SCENE_VIEW_BINDING, STRUCTURED_SCENE_WGSL_DECLS, Sm3WgslError,
    TEXTURE_TABLE_BINDING_2D, TEXTURE_TABLE_BINDING_3D, TEXTURE_TABLE_BINDING_CUBE,
    TEXTURE_TABLE_BINDING_SAMPLERS, TEXTURE_TABLE_GROUP, lower_pass_to_wgsl,
    lower_pass_to_wgsl_with_exit_clip, pass_fragment_alpha_test_entry, srgb_output_wgsl,
    texture_slot_rows, texture_slot_word,
};
