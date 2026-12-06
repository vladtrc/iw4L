pub const REFERENCE_CODE_CONSTANTS: &[(&str, u16)] = &[
    ("LIGHT_POSITION", 0x0),
    ("LIGHT_DIFFUSE", 0x1),
    ("LIGHT_SPECULAR", 0x2),
    ("LIGHT_SPOTDIR", 0x3),
    ("LIGHT_SPOTFACTORS", 0x4),
    ("LIGHT_FALLOFF_PLACEMENT", 0x5),
    ("PARTICLE_CLOUD_COLOR", 0x6),
    ("GAMETIME", 0x7),
    ("PIXEL_COST_FRACS", 0x8),
    ("PIXEL_COST_DECODE", 0x9),
    ("FILTER_TAP_0", 0xa),
    ("FILTER_TAP_1", 0xb),
    ("FILTER_TAP_2", 0xc),
    ("FILTER_TAP_3", 0xd),
    ("FILTER_TAP_4", 0xe),
    ("FILTER_TAP_5", 0xf),
    ("FILTER_TAP_6", 0x10),
    ("FILTER_TAP_7", 0x11),
    ("COLOR_MATRIX_R", 0x12),
    ("COLOR_MATRIX_G", 0x13),
    ("COLOR_MATRIX_B", 0x14),
    ("SHADOWMAP_POLYGON_OFFSET", 0x15),
    ("RENDER_TARGET_SIZE", 0x16),
    ("DOF_EQUATION_VIEWMODEL_AND_FAR_BLUR", 0x17),
    ("DOF_EQUATION_SCENE", 0x18),
    ("DOF_LERP_SCALE", 0x19),
    ("DOF_LERP_BIAS", 0x1a),
    ("DOF_ROW_DELTA", 0x1b),
    ("MOTION_MATRIX_X", 0x1c),
    ("MOTION_MATRIX_Y", 0x1d),
    ("MOTION_MATRIX_W", 0x1e),
    ("SHADOWMAP_SWITCH_PARTITION", 0x1f),
    ("SHADOWMAP_SCALE", 0x20),
    ("ZNEAR", 0x21),
    ("LIGHTING_LOOKUP_SCALE", 0x22),
    ("DEBUG_BUMPMAP", 0x23),
    ("MATERIAL_COLOR", 0x24),
    ("FOG", 0x25),
    ("FOG_COLOR_LINEAR", 0x26),
    ("FOG_COLOR_GAMMA", 0x27),
    ("FOG_SUN_CONSTS", 0x28),
    ("FOG_SUN_COLOR_LINEAR", 0x29),
    ("FOG_SUN_COLOR_GAMMA", 0x2a),
    ("FOG_SUN_DIR", 0x2b),
    ("GLOW_SETUP", 0x2c),
    ("GLOW_APPLY", 0x2d),
    ("COLOR_BIAS", 0x2e),
    ("COLOR_TINT_BASE", 0x2f),
    ("COLOR_TINT_DELTA", 0x30),
    ("COLOR_TINT_QUADRATIC_DELTA", 0x31),
    ("OUTDOOR_FEATHER_PARMS", 0x32),
    ("ENVMAP_PARMS", 0x33),
    ("SUN_SHADOWMAP_PIXEL_ADJUST", 0x34),
    ("SPOT_SHADOWMAP_PIXEL_ADJUST", 0x35),
    ("COMPOSITE_FX_DISTORTION", 0x36),
    ("POSTFX_FADE_EFFECT", 0x37),
    ("VIEWPORT_DIMENSIONS", 0x38),
    ("FRAMEBUFFER_READ", 0x39),
    ("BASE_LIGHTING_COORDS", 0x3a),
    ("LIGHT_PROBE_AMBIENT", 0x3b),
    ("NEARPLANE_ORG", 0x3c),
    ("NEARPLANE_DX", 0x3d),
    ("NEARPLANE_DY", 0x3e),
    ("CLIP_SPACE_LOOKUP_SCALE", 0x3f),
    ("CLIP_SPACE_LOOKUP_OFFSET", 0x40),
    ("PARTICLE_CLOUD_MATRIX0", 0x41),
    ("PARTICLE_CLOUD_MATRIX1", 0x42),
    ("PARTICLE_CLOUD_MATRIX2", 0x43),
    ("PARTICLE_CLOUD_SPARK_COLOR0", 0x44),
    ("PARTICLE_CLOUD_SPARK_COLOR1", 0x45),
    ("PARTICLE_CLOUD_SPARK_COLOR2", 0x46),
    ("PARTICLE_FOUNTAIN_PARM0", 0x47),
    ("PARTICLE_FOUNTAIN_PARM1", 0x48),
    ("DEPTH_FROM_CLIP", 0x49),
    ("CODE_MESH_ARG_0", 0x4a),
    ("CODE_MESH_ARG_1", 0x4b),
    ("VIEW_MATRIX", 0x4c),
    ("INVERSE_VIEW_MATRIX", 0x4d),
    ("TRANSPOSE_VIEW_MATRIX", 0x4e),
    ("INVERSE_TRANSPOSE_VIEW_MATRIX", 0x4f),
    ("PROJECTION_MATRIX", 0x50),
    ("INVERSE_PROJECTION_MATRIX", 0x51),
    ("TRANSPOSE_PROJECTION_MATRIX", 0x52),
    ("INVERSE_TRANSPOSE_PROJECTION_MATRIX", 0x53),
    ("VIEW_PROJECTION_MATRIX", 0x54),
    ("INVERSE_VIEW_PROJECTION_MATRIX", 0x55),
    ("TRANSPOSE_VIEW_PROJECTION_MATRIX", 0x56),
    ("INVERSE_TRANSPOSE_VIEW_PROJECTION_MATRIX", 0x57),
    ("SHADOW_LOOKUP_MATRIX", 0x58),
    ("INVERSE_SHADOW_LOOKUP_MATRIX", 0x59),
    ("TRANSPOSE_SHADOW_LOOKUP_MATRIX", 0x5a),
    ("INVERSE_TRANSPOSE_SHADOW_LOOKUP_MATRIX", 0x5b),
    ("WORLD_OUTDOOR_LOOKUP_MATRIX", 0x5c),
    ("INVERSE_WORLD_OUTDOOR_LOOKUP_MATRIX", 0x5d),
    ("TRANSPOSE_WORLD_OUTDOOR_LOOKUP_MATRIX", 0x5e),
    ("INVERSE_TRANSPOSE_WORLD_OUTDOOR_LOOKUP_MATRIX", 0x5f),
    ("WORLD_MATRIX0", 0x60),
    ("INVERSE_WORLD_MATRIX0", 0x61),
    ("TRANSPOSE_WORLD_MATRIX0", 0x62),
    ("INVERSE_TRANSPOSE_WORLD_MATRIX0", 0x63),
    ("WORLD_VIEW_MATRIX0", 0x64),
    ("INVERSE_WORLD_VIEW_MATRIX0", 0x65),
    ("TRANSPOSE_WORLD_VIEW_MATRIX0", 0x66),
    ("INVERSE_TRANSPOSE_WORLD_VIEW_MATRIX0", 0x67),
    ("WORLD_VIEW_PROJECTION_MATRIX0", 0x68),
    ("INVERSE_WORLD_VIEW_PROJECTION_MATRIX0", 0x69),
    ("TRANSPOSE_WORLD_VIEW_PROJECTION_MATRIX0", 0x6a),
    ("INVERSE_TRANSPOSE_WORLD_VIEW_PROJECTION_MATRIX0", 0x6b),
    ("WORLD_MATRIX1", 0x6c),
    ("INVERSE_WORLD_MATRIX1", 0x6d),
    ("TRANSPOSE_WORLD_MATRIX1", 0x6e),
    ("INVERSE_TRANSPOSE_WORLD_MATRIX1", 0x6f),
    ("WORLD_VIEW_MATRIX1", 0x70),
    ("INVERSE_WORLD_VIEW_MATRIX1", 0x71),
    ("TRANSPOSE_WORLD_VIEW_MATRIX1", 0x72),
    ("INVERSE_TRANSPOSE_WORLD_VIEW_MATRIX1", 0x73),
    ("WORLD_VIEW_PROJECTION_MATRIX1", 0x74),
    ("INVERSE_WORLD_VIEW_PROJECTION_MATRIX1", 0x75),
    ("TRANSPOSE_WORLD_VIEW_PROJECTION_MATRIX1", 0x76),
    ("INVERSE_TRANSPOSE_WORLD_VIEW_PROJECTION_MATRIX1", 0x77),
    ("WORLD_MATRIX2", 0x78),
    ("INVERSE_WORLD_MATRIX2", 0x79),
    ("TRANSPOSE_WORLD_MATRIX2", 0x7a),
    ("INVERSE_TRANSPOSE_WORLD_MATRIX2", 0x7b),
    ("WORLD_VIEW_MATRIX2", 0x7c),
    ("INVERSE_WORLD_VIEW_MATRIX2", 0x7d),
    ("TRANSPOSE_WORLD_VIEW_MATRIX2", 0x7e),
    ("INVERSE_TRANSPOSE_WORLD_VIEW_MATRIX2", 0x7f),
    ("WORLD_VIEW_PROJECTION_MATRIX2", 0x80),
    ("INVERSE_WORLD_VIEW_PROJECTION_MATRIX2", 0x81),
    ("TRANSPOSE_WORLD_VIEW_PROJECTION_MATRIX2", 0x82),
    ("INVERSE_TRANSPOSE_WORLD_VIEW_PROJECTION_MATRIX2", 0x83),
];

pub const REFERENCE_CODE_TEXTURES: &[(&str, u16)] = &[
    ("BLACK", 0x0),
    ("WHITE", 0x1),
    ("IDENTITY_NORMAL_MAP", 0x2),
    ("MODEL_LIGHTING", 0x3),
    ("LIGHTMAP_PRIMARY", 0x4),
    ("LIGHTMAP_SECONDARY", 0x5),
    ("SHADOWMAP_SUN", 0x6),
    ("SHADOWMAP_SPOT", 0x7),
    ("FEEDBACK", 0x8),
    ("RESOLVED_POST_SUN", 0x9),
    ("RESOLVED_SCENE", 0xa),
    ("POST_EFFECT_0", 0xb),
    ("POST_EFFECT_1", 0xc),
    ("LIGHT_ATTENUATION", 0xd),
    ("OUTDOOR", 0xe),
    ("FLOATZ", 0xf),
    ("PROCESSED_FLOATZ", 0x10),
    ("RAW_FLOATZ", 0x11),
    ("HALF_PARTICLES", 0x12),
    ("HALF_PARTICLES_Z", 0x13),
    ("CASE_TEXTURE", 0x14),
    ("CINEMATIC_Y", 0x15),
    ("CINEMATIC_CR", 0x16),
    ("CINEMATIC_CB", 0x17),
    ("CINEMATIC_A", 0x18),
    ("REFLECTION_PROBE", 0x19),
    ("ALTERNATE_SCENE", 0x1a),
];
pub fn reference_code_constant_index(name: &str) -> Option<u16> {
    REFERENCE_CODE_CONSTANTS
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, index)| *index)
}

pub fn reference_code_texture_index(name: &str) -> Option<u32> {
    REFERENCE_CODE_TEXTURES
        .iter()
        .find(|(known, _)| *known == name)
        .map(|(_, index)| u32::from(*index))
}

pub const fn reference_code_bytes_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Build a source-to-reference lookup for a bank that preserves reference
/// ordering but inserts extra codes. Each run is (first, last, source offset),
/// with inclusive reference indices. Codes outside the runs remain unmapped.
pub const fn build_reference_code_remap<const N: usize>(
    reference: &[(&str, u16)],
    runs: &[(u16, u16, u16)],
) -> [Option<u16>; N] {
    let mut out = [None; N];
    let mut i = 0;
    while i < reference.len() {
        let (_, index) = reference[i];
        let mut j = 0;
        while j < runs.len() {
            let (first, last, offset) = runs[j];
            if index >= first && index <= last {
                out[index as usize + offset as usize] = Some(index);
                break;
            }
            j += 1;
        }
        i += 1;
    }
    out
}
