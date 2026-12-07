
pub const GFX_STATIC_MODEL_INST_SIZE: usize = 0x24;


pub const GFX_STATIC_MODEL_INST_LIGHTING_ORIGIN: usize = 0x18;



pub const GFX_STATIC_MODEL_DRAW_INST_PRIMARY_LIGHT_INDEX: usize = 0x3d;

pub const GFX_STATIC_MODEL_DRAW_INST_SAMPLE_SELECTOR: usize =
    GFX_STATIC_MODEL_DRAW_INST_PRIMARY_LIGHT_INDEX;

pub const GFX_STATIC_MODEL_DRAW_INST_FLAGS: usize = 0x3e;

pub const STATIC_MODEL_FLAG_NO_CAST_SHADOW: u8 = 0x10;







#[inline]
pub const fn model_lighting_handle_from_entry(entry: u16) -> u16 {
    entry.wrapping_add(1)
}

pub const MODEL_LIGHTING_WARN_CACHE_ALLOC_FAILED: u32 = 4;



#[inline]
pub fn lighting_origin_from_inst_bytes(inst: &[u8]) -> Option<[f32; 3]> {
    if inst.len() < GFX_STATIC_MODEL_INST_SIZE {
        return None;
    }
    let o = GFX_STATIC_MODEL_INST_LIGHTING_ORIGIN;
    let x = f32::from_le_bytes(inst[o..o + 4].try_into().ok()?);
    let y = f32::from_le_bytes(inst[o + 4..o + 8].try_into().ok()?);
    let z = f32::from_le_bytes(inst[o + 8..o + 12].try_into().ok()?);
    Some([x, y, z])
}
