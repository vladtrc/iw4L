pub const LIGHT_GRID_RLE_BASE_STRIDE: usize = 3;

#[inline]
pub const fn light_grid_rle_run_stride(row_count: u16) -> usize {
    LIGHT_GRID_RLE_BASE_STRIDE + (row_count > 0xff) as usize
}
