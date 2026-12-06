use crate::Bounds;



pub const SCENE_DOBJ_GATE_IDLE: u32 = 0;

pub const SCENE_DOBJ_GATE_UPDATING: u32 = 1;

pub const SCENE_DOBJ_GATE_BOUNDED: u32 = 2;

pub const SCENE_DOBJ_GATE_SKINNING: u32 = 3;

pub const SCENE_DOBJ_GATE_FAILED: u32 = 4;

#[derive(Clone, Copy, Debug)]
pub struct DObjAnimMat {
    pub quat: [f32; 4],
    pub trans: [f32; 3],
    pub trans_weight: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct XBoneInfoBounds {
    pub mid: [f32; 3],
    pub half: [f32; 3],
}

pub const GFX_CFG_ENT_COUNT: u32 = 0x800;

#[must_use]
pub fn scene_dobj_gate_begin(gate: &mut u32) -> bool {
    if *gate == SCENE_DOBJ_GATE_IDLE {
        *gate = SCENE_DOBJ_GATE_UPDATING;
        true
    } else {
        false
    }
}

#[must_use]
pub fn scene_ent_frustum_hides(bounds: Bounds, planes: &[[f32; 4]]) -> bool {
    let (mid, half) = (bounds.mid(), bounds.half());
    planes.iter().any(|&plane| {
        let dist = plane[0] * mid[0] + plane[1] * mid[1] + plane[2] * mid[2] + plane[3];
        let radius = half[0] * absf(plane[0]) + half[1] * absf(plane[1]) + half[2] * absf(plane[2]);
        dist + radius <= 0.0
    })
}

#[must_use]
pub fn scene_ent_inner_planes(
    planes: &[[f32; 4]],
    plane_begin: u8,
    plane_count: u8,
) -> &[[f32; 4]] {
    let begin = usize::from(plane_begin);
    let end = usize::from(plane_count).min(planes.len());
    planes.get(begin..end).unwrap_or(&[])
}

#[must_use]
pub fn scene_ent_sphere_hides(origin: [f32; 3], radius: f32, planes: &[[f32; 4]]) -> bool {
    planes.iter().any(|&plane| {
        let dist = plane[0] * origin[0] + plane[1] * origin[1] + plane[2] * origin[2] + plane[3];
        dist + radius <= 0.0
    })
}

#[must_use]
pub fn scene_dobj_initial_bounds(origin: [f32; 3], radius: f32) -> Bounds {
    Bounds::from_mid_half(origin, [radius, radius, radius])
}

#[must_use]
pub fn scene_ent_needs_bound_worker(gate: u32) -> bool {
    gate < SCENE_DOBJ_GATE_BOUNDED
}

pub fn mark_scene_ent_visible(table: &mut [u8], entnum: u32) {
    if let Some(slot) = table.get_mut(entnum as usize) {
        *slot = 1;
    }
}

#[must_use]
pub fn scene_ent_is_visible(table: &[u8], entnum: u32) -> bool {
    table.get(entnum as usize).copied().unwrap_or(0) != 0
}

pub fn or_shift_part_bits(dst: &mut [u32; 6], src: [u32; 6], bone_base: u32) {
    anim_iw4::or_shift_part_bits(dst, src, bone_base);
}

pub fn set_scene_ent_part_bit(words: &mut [u32; 6], bone: usize) {
    anim_iw4::set_hide_part_bit(words, bone);
}



fn absf(v: f32) -> f32 {
    libm::fabsf(v)
}
