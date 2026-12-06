pub const FX_STATUS_REF_COUNT_MASK_IW4: u32 = 0x1fff;


pub const FX_STATUS_HAS_PENDING_LOOP_ELEMS: u32 = 0x8000;

pub const FX_STATUS_OWNED_EFFECTS_MASK: u32 = 0x03ff_0000;




#[inline]
pub const fn status_is_unique_done(status: u32) -> bool {
    (status & FX_STATUS_REF_COUNT_MASK_IW4) == 1
}
