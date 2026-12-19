use d3d9_sm3::{AlphaTest, PASS_FRAGMENT_ENTRY, ShaderStage, pass_fragment_alpha_test_entry};

use crate::runtime::RuntimeShaderStage;

pub use d3d9_sm3::{
    SUPPORTED_OPCODE_SURFACE, Sm3Destination, Sm3Instruction, Sm3InstructionBody, Sm3IrError,
    Sm3LoweringRefusal, Sm3Opcode, Sm3ProgramIr, Sm3Register, Sm3RegisterFile, Sm3RelativeAddress,
    Sm3Source, Sm3SourceModifier, validate_supported_opcode_surface,
};

fn to_stage(stage: RuntimeShaderStage) -> ShaderStage {
    match stage {
        RuntimeShaderStage::Vertex => ShaderStage::Vertex,
        RuntimeShaderStage::Pixel => ShaderStage::Pixel,
    }
}

pub fn decode_sm3_program(
    bytes: &[u8],
    expected_stage: RuntimeShaderStage,
) -> Result<Sm3ProgramIr, Sm3IrError> {
    d3d9_sm3::decode_sm3_program(bytes, to_stage(expected_stage))
}

/// Pass shaders are compiled with one fragment entry per row here, and a
/// draw finds its entry by position: both sides read this one table.
pub const MATERIAL_ALPHA_TESTS: [AlphaTest; 4] = [
    AlphaTest::from_raw(5, 0),
    AlphaTest::from_raw(2, 128),
    AlphaTest::from_raw(7, 128),
    AlphaTest::from_raw(7, 255),
];

pub fn alpha_test_fragment_entry(alpha_test: Option<AlphaTest>) -> String {
    match alpha_test {
        None => String::from(PASS_FRAGMENT_ENTRY),
        Some(test) => pass_fragment_alpha_test_entry(
            MATERIAL_ALPHA_TESTS
                .iter()
                .position(|entry| *entry == test)
                .expect("uncompiled material alpha-test state"),
        ),
    }
}
