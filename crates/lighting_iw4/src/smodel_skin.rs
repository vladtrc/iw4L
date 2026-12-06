pub const SMC_UNIT_VEC_FIXED_SCALE: f32 = 32768.0;

pub const SMC_UNIT_VEC_SCALE_BIAS: i32 = 0xc0;

pub const SMC_UNIT_VEC_CENTER: i32 = 0x7f;

pub const SMC_UNIT_VEC_PACK_BIAS: i32 = 0x3fc0_0000;

pub const SMC_UNIT_VEC_OUT_W: u8 = 0x40;

const PACKED_STRIDE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmcSkinError {
    ShortDest,
}

#[must_use]
pub fn setup_transform_unit_vec(m: &[f32; 16]) -> [i32; 9] {
    let scale = |i: usize| libm::roundf(m[i] * SMC_UNIT_VEC_FIXED_SCALE) as i32;
    [
        scale(0),
        scale(1),
        scale(2),
        scale(4),
        scale(5),
        scale(6),
        scale(8),
        scale(9),
        scale(10),
    ]
}

#[must_use]
pub fn local_transform_unit_vec(fixed: &[i32; 9], packed: u32) -> u32 {
    let b0 = (packed & 0xff) as i32;
    let b1 = ((packed >> 8) & 0xff) as i32;
    let b2 = ((packed >> 16) & 0xff) as i32;
    let b3 = (packed >> 24) as i32;
    let scale = b3 + SMC_UNIT_VEC_SCALE_BIAS;
    let ix = (b0 - SMC_UNIT_VEC_CENTER) * scale;
    let iy = (b1 - SMC_UNIT_VEC_CENTER) * scale;
    let iz = (b2 - SMC_UNIT_VEC_CENTER) * scale;
    let pack = |a: i32, b: i32, c: i32| {
        a.wrapping_mul(ix)
            .wrapping_add(b.wrapping_mul(iy))
            .wrapping_add(c.wrapping_mul(iz))
            .wrapping_add(SMC_UNIT_VEC_PACK_BIAS)
            >> 23
    };
    u32::from_le_bytes([
        pack(fixed[0], fixed[3], fixed[6]) as u8,
        pack(fixed[1], fixed[4], fixed[7]) as u8,
        pack(fixed[2], fixed[5], fixed[8]) as u8,
        SMC_UNIT_VEC_OUT_W,
    ])
}

fn f32_at(row: &[u8; PACKED_STRIDE], off: usize) -> f32 {
    f32::from_le_bytes([row[off], row[off + 1], row[off + 2], row[off + 3]])
}

fn u32_at(row: &[u8; PACKED_STRIDE], off: usize) -> u32 {
    u32::from_le_bytes([row[off], row[off + 1], row[off + 2], row[off + 3]])
}

fn write_f32(out: &mut [u8], off: usize, v: f32) {
    out[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

fn write_u32(out: &mut [u8], off: usize, v: u32) {
    out[off..off + 4].copy_from_slice(&v.to_le_bytes());
}

pub fn skin_xsurface_unique_vert(
    dest: &mut [u8; PACKED_STRIDE],
    src: &[u8; PACKED_STRIDE],
    m: &[f32; 16],
    fixed_norm_axis: &[i32; 9],
) {
    let x = f32_at(src, 0);
    let y = f32_at(src, 4);
    let z = f32_at(src, 8);
    write_f32(dest, 0, m[0] * x + m[4] * y + m[8] * z + m[12]);
    write_f32(dest, 4, m[1] * x + m[5] * y + m[9] * z + m[13]);
    write_f32(dest, 8, m[2] * x + m[6] * y + m[10] * z + m[14]);
    write_u32(
        dest,
        12,
        local_transform_unit_vec(fixed_norm_axis, u32_at(src, 12)),
    );
    dest[16..24].copy_from_slice(&src[16..24]);
    write_u32(
        dest,
        24,
        local_transform_unit_vec(fixed_norm_axis, u32_at(src, 24)),
    );
    write_u32(
        dest,
        28,
        local_transform_unit_vec(fixed_norm_axis, u32_at(src, 28)),
    );
}

pub fn skin_xsurface_unique_verts(
    dest: &mut [[u8; PACKED_STRIDE]],
    src: &[[u8; PACKED_STRIDE]],
    m: &[f32; 16],
    fixed_norm_axis: &[i32; 9],
) -> Result<(), SmcSkinError> {
    if dest.len() < src.len() {
        return Err(SmcSkinError::ShortDest);
    }
    for (out, row) in dest.iter_mut().zip(src.iter()) {
        skin_xsurface_unique_vert(out, row, m, fixed_norm_axis);
    }
    Ok(())
}
