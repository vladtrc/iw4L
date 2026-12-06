

pub const FX_EFFECT_SLOT_SIZE: usize = 0x90;


pub const FX_EFFECT_POOL_CAPACITY: u32 = 0x400;

pub const FX_ELEM_RUNTIME_STRIDE: usize = 0x28;

pub const FX_ELEM_POOL_CAPACITY: u32 = 0x800;

pub const FX_TRAIL_RUNTIME_STRIDE: usize = 0x10;

pub const FX_TRAIL_POOL_CAPACITY: u32 = 0x80;

pub const FX_TRAIL_ELEM_RUNTIME_STRIDE: usize = 0x20;

pub const FX_TRAIL_ELEM_POOL_CAPACITY: u32 = 0x800;

pub const FX_EFFECT_HANDLE_RING_SIZE: u32 = 0x400;


pub const FX_PLAY_BOLT_NONE: u32 = 0x7ff;

pub const FX_ENTITYNUM_WORLD: u32 = 0x7fe;

pub const FX_SPAWN_BOLT_NONE: u32 = 0xfff;

pub const FX_SPOT_LIGHT_LIMIT: i32 = 1;


pub const FX_WARN_ELEM_LIMIT: u32 = 0x31;




#[inline]
pub const fn effect_handle_from_byte_offset(byte_offset: u32) -> u16 {
    (byte_offset >> 2) as u16
}

#[inline]
pub const fn effect_handle_for_slot(slot: u32) -> u16 {
    effect_handle_from_byte_offset(slot.wrapping_mul(FX_EFFECT_SLOT_SIZE as u32))
}

#[inline]
pub const fn elem_handle_from_ptr_delta(byte_delta: u32) -> u16 {
    (byte_delta >> 2) as u16
}

#[inline]
pub const fn trail_handle_from_byte_offset(byte_offset: u32) -> u16 {
    (byte_offset >> 2) as u16
}

#[inline]
pub const fn trail_handle_for_slot(slot: u32) -> u16 {
    trail_handle_from_byte_offset(slot.wrapping_mul(FX_TRAIL_RUNTIME_STRIDE as u32))
}

#[inline]
pub const fn trail_elem_handle_for_slot(slot: u32) -> u16 {
    trail_handle_from_byte_offset(slot.wrapping_mul(FX_TRAIL_ELEM_RUNTIME_STRIDE as u32))
}
