
#[inline]
pub fn mark_sphere_hits_bounds(
    origin: [f32; 3],
    radius_sq: f32,
    mid: [f32; 3],
    half: [f32; 3],
) -> bool {
    let mut acc = 0.0f32;
    let mut i = 0;
    while i < 3 {
        let mut a = (origin[i] - mid[i]).abs() - half[i];
        if a < 0.0 {
            a = 0.0;
        }
        acc += a * a;
        i += 1;
    }
    acc <= radius_sq
}

pub fn mark_model_local_box(
    mark_origin: [f32; 3],
    mark_radius: f32,
    model_origin: [f32; 3],
    axis: [[f32; 3]; 3],
    scale: f32,
) -> Option<([f32; 3], [f32; 3])> {
    if (scale <= 0.0 || scale.is_nan()) || !scale.is_finite() || !mark_radius.is_finite() {
        return None;
    }
    let inv = 1.0 / scale;
    let dx = mark_origin[0] - model_origin[0];
    let dy = mark_origin[1] - model_origin[1];
    let dz = mark_origin[2] - model_origin[2];
    let mut local = [0.0f32; 3];
    let mut i = 0;
    while i < 3 {
        local[i] = (axis[i][0] * dx + axis[i][1] * dy + axis[i][2] * dz) * inv;
        i += 1;
    }
    let r = mark_radius * inv;
    Some((
        [local[0] - r, local[1] - r, local[2] - r],
        [local[0] + r, local[1] + r, local[2] + r],
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkWorldBoundsHits {
    pub hit: u32,

    pub raw: u32,

    pub capped: bool,
}

#[inline]
pub fn mark_sorted_bit_surf(sorted_surf_index: &[u16], bit: usize) -> Option<usize> {
    sorted_surf_index.get(bit).copied().map(usize::from)
}
