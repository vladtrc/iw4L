pub use d3d9_sm3::state::{
    D3DCMP_ALWAYS, D3DCMP_EQUAL, D3DCMP_LESS, D3DCMP_LESSEQUAL, D3DRS_ZENABLE, D3DRS_ZFUNC,
    D3DRS_ZWRITEENABLE,
};

pub const GFXS1_DEPTHWRITE: u32 = 0x1;

pub const GFXS1_DEPTHTEST_DISABLE: u32 = 0x2;







pub const S_DEPTH_TEST_TABLE: [u32; 4] =
    [D3DCMP_ALWAYS, D3DCMP_LESS, D3DCMP_EQUAL, D3DCMP_LESSEQUAL];

#[inline]
pub const fn depth_test_enable(word1: u32) -> bool {
    (word1 & GFXS1_DEPTHTEST_DISABLE) == 0
}
