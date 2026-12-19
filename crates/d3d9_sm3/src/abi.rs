use alloc::vec::Vec;

use crate::ir::Sm3Register;

pub use crate::decl::{DeclType, Semantic};
pub use crate::state::{ALPHA_REF_SCALE, AlphaTest, CompareFunc};

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SamplerTextureDimension {
    D2,
    Cube,
    D3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VertexInput {
    pub register: Sm3Register,
    pub location: Option<u32>,
    pub decl_type: Option<DeclType>,
    pub semantic: Semantic,
}

pub fn missing_vertex_element(semantic: Semantic) -> [f32; 4] {
    match semantic.usage {
        crate::decl::D3DDECLUSAGE_COLOR | crate::decl::D3DDECLUSAGE_TEXCOORD => {
            [0.0, 0.0, 0.0, 1.0]
        }
        _ => [0.0, 0.0, 0.0, 0.0],
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VaryingLink {
    pub semantic: Semantic,
    pub vertex_register: Sm3Register,
    pub pixel_register: Option<Sm3Register>,
    pub location: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ConstantBindingKind {
    /// Legacy flat-arena lookup: `sm3_constants.c[arena_base + reg]`.
    #[default]
    FlatArena,
    /// `def cN, ...` inside SM3 bytecode (emitted by `emit_prologue`).
    ProgramDefined,
    /// Compile-time technique literal words (inlined directly into WGSL).
    Literal([u32; 4]),
    /// Immutable per-material constant stored in `sm3_constants.c[draw.mat_const_base + stage_off + reg]`.
    Material,
    /// Per-view / per-draw / per-light code constant identified by `(index, row)`.
    Code { index: u16, row: u8 },
}

/// Bit flag in `Sm3DrawInstance.flags`: draw uses `viewmodel_clip_from_world`,
/// `viewmodel_view_proj_rows`, and `DEPTH_FROM_CLIP = (0, 0, 0, -1)`.
pub const DRAW_FLAG_VIEWMODEL: u32 = 1 << 0;
/// Encode linear fragment RGB for a raw UNORM attachment.
pub const DRAW_FLAG_SRGB_ENCODE: u32 = 1 << 1;
/// Decode raw fragment RGB for an sRGB attachment.
pub const DRAW_FLAG_SRGB_DECODE: u32 = 1 << 2;

/// Returns whether a code constant `(index, row)` can be served directly from
/// `Sm3ViewGlobals`, `Sm3DrawInstance`, or `Sm3SceneLight` without flat-arena packing.
pub const fn is_structured_code_supported(index: u16, row: u8) -> bool {
    match index {
        // Per-object transform matrices derived on GPU from draw.world_from_local + sm3_view.
        0x62 | 0x65 | 0x66 | 0x67 | 0x6a => row < 4,
        // Per-view / shadow / outdoor 4x4 matrices stored in sm3_view.matrices (or sm3_lights[i].shadow_lookup for 0x5a).
        0x4c..=0x5f => row < 4,
        // ParticleCloud per-draw constants (0x06, 0x41..=0x48), CodeMesh args (0x4a..=0x4b),
        // and secondary/non-transposed per-object matrices (0x60..=0x83) use flat-arena fallback.
        0x06 | 0x41..=0x48 | 0x4a..=0x4b | 0x60..=0x83 => false,
        // T5 per-local-light leftover constants (0x205..=0x20f) and T6 per-surface SH (0x303..=0x305, 0x30c..=0x30e).
        0x205..=0x20f | 0x303..=0x305 | 0x30c..=0x30e => false,
        // All other global / per-light / per-object scalar code constants (row 0).
        _ => row == 0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConstantSlot {
    pub register: u16,

    pub program_defined: bool,

    pub binding: ConstantBindingKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SamplerSlot {
    pub register: u16,
    pub dimension: SamplerTextureDimension,

    pub depth_compare: bool,
    pub spot_shadow: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PassLoweringAbi {
    pub vertex_inputs: Vec<VertexInput>,
    pub position: VaryingLink,
    pub varyings: Vec<VaryingLink>,
    pub vertex_constants: Vec<ConstantSlot>,
    pub pixel_constants: Vec<ConstantSlot>,
    pub samplers: Vec<SamplerSlot>,

    pub alpha_tests: Vec<AlphaTest>,

    pub depth_to_colour: bool,

    pub allow_structured: bool,
}
