pub fn unpack_unit_vec(packed: u32) -> [f32; 3] {
    dpvs_iw4::skin_unpack_unit_vec(packed)
}

pub fn pack_unit_vec(v: [f32; 3]) -> u32 {
    let n = normalize_or_up(v);
    let mut out = 0u32;
    let mut best_dir = f32::MAX;
    let mut best_len = f32::MAX;
    for scale_byte in 0..=255u8 {
        let w = f32::from(scale_byte) + 192.0;
        let encode = 32_385.0 / w;
        let b0 = (n[0] * encode + 127.5) as i32 as i8 as u8;
        let b1 = (n[1] * encode + 127.5) as i32 as i8 as u8;
        let b2 = (n[2] * encode + 127.5) as i32 as i8 as u8;
        let scale = w / 32_385.0;
        let d0 = (f32::from(b0) - 127.0) * scale;
        let d1 = (f32::from(b1) - 127.0) * scale;
        let d2 = (f32::from(b2) - 127.0) * scale;
        let len_sq = d0 * d0 + d1 * d1 + d2 * d2;
        if !(0.998_000_5..=1.002_001_5).contains(&len_sq) {
            continue;
        }
        let len = len_sq.sqrt();
        let len_error = (len - 1.0).abs();
        if len_error >= 0.001 {
            continue;
        }
        let dir_error = ((d0 / len) * n[0] + (d1 / len) * n[1] + (d2 / len) * n[2] - 1.0).abs();
        if best_dir > dir_error || (best_dir <= dir_error && best_len > len_error) {
            best_dir = dir_error;
            best_len = len_error;
            out = u32::from_le_bytes([b0, b1, b2, scale_byte]);
            if len_error + dir_error == 0.0 {
                break;
            }
        }
    }
    out
}

pub fn normalize_or_up(v: [f32; 3]) -> [f32; 3] {
    let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if length == 0.0 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / length, v[1] / length, v[2] / length]
    }
}

pub fn half_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits & 0x8000) << 16;
    let exponent = (bits >> 10) & 0x1f;
    let mantissa = u32::from(bits & 0x03ff);
    let value = match exponent {
        0 if mantissa == 0 => sign,
        0 => {
            let mut mantissa = mantissa;
            let mut exponent = -14i32;
            while mantissa & 0x0400 == 0 {
                mantissa <<= 1;
                exponent -= 1;
            }
            sign | (((exponent + 127) as u32) << 23) | ((mantissa & 0x03ff) << 13)
        }
        0x1f => sign | 0x7f80_0000 | (mantissa << 13),
        _ => sign | ((u32::from(exponent) + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(value)
}

pub fn unpack_packed_tex_coords(packed: u32) -> [f32; 2] {
    [
        half_to_f32((packed >> 16) as u16),
        half_to_f32(packed as u16),
    ]
}

pub fn unpack_color_u8(packed: u32) -> [u8; 4] {
    let [b, g, r, a] = packed.to_le_bytes();
    [r, g, b, a]
}

pub fn unpack_color(packed: u32) -> [f32; 4] {
    let [r, g, b, a] = unpack_color_u8(packed);
    [
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
        f32::from(a) / 255.0,
    ]
}
