use crate::scene_ent_bounds::{SCENE_DOBJ_GATE_BOUNDED, SCENE_DOBJ_GATE_SKINNING};

pub const SCENE_ENT_SKIN_ENTRY_BYTES: u32 = 0x1c;

pub const SCENE_ENT_SKIN_PLACEMENT_BYTES: u32 = 0x20;





pub const SCENE_ENT_SKIN_HIDDEN_BYTES: u32 = 4;

pub const SCENE_ENT_SKIN_HIDDEN_TAG: i32 = -3;

pub const SCENE_ENT_SKIN_LOCAL_BYTES: u32 = 0x1ee4;

pub const SCENE_ENT_SKIN_FRAME_BYTES: u32 = 0x2_0000;

pub const SCENE_ENT_CULL_LOD_COUNT: usize = 32;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreSkinSurface {
    pub part_bits: [u32; 6],

    pub vert_count: u16,

    pub deformed: bool,

    pub vert_list_count: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct PreSkinModel<'a> {
    pub lod: i8,

    pub bone_count: u8,

    pub surfaces: &'a [PreSkinSurface],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneEntSkinEntry {
    pub model: u16,

    pub surface: u16,

    pub tag: i32,

    pub bone_base: u8,

    pub bone_count: u8,
    pub bytes: u32,
}

impl SceneEntSkinEntry {
    #[must_use]
    pub fn hidden(self) -> bool {
        self.tag == SCENE_ENT_SKIN_HIDDEN_TAG
    }

    #[must_use]
    pub fn stream_draws(entries: &[Self], model: u16, surface: u16) -> bool {
        match entries
            .iter()
            .copied()
            .find(|entry| entry.model == model && entry.surface == surface)
        {
            Some(entry) => !entry.hidden(),
            None => entries.is_empty(),
        }
    }

    #[must_use]
    pub fn rigid_placements(self) -> Option<u32> {
        if self.tag < SCENE_ENT_SKIN_HIDDEN_TAG {
            u32::try_from(SCENE_ENT_SKIN_HIDDEN_TAG - self.tag).ok()
        } else {
            None
        }
    }

    #[must_use]
    pub fn cmd_bytes(self) -> u32 {
        scene_ent_skin_cmd_bytes(self.tag)
    }
}

#[must_use]
pub fn scene_ent_skin_cmd_bytes(tag: i32) -> u32 {
    if tag == SCENE_ENT_SKIN_HIDDEN_TAG {
        SCENE_ENT_SKIN_HIDDEN_BYTES
    } else if tag < SCENE_ENT_SKIN_HIDDEN_TAG {
        let lists = u32::try_from(SCENE_ENT_SKIN_HIDDEN_TAG.saturating_sub(tag)).unwrap_or(0);
        SCENE_ENT_SKIN_ENTRY_BYTES
            .saturating_add(lists.saturating_mul(SCENE_ENT_SKIN_PLACEMENT_BYTES))
    } else {
        SCENE_ENT_SKIN_ENTRY_BYTES
    }
}


pub const SKIN_VERT_INFO_BLEND_STRIDE: [u32; 4] = [2, 6, 10, 14];











pub const SKIN_PACKED_UNIT_VEC_W: u8 = 0x3f;

pub const SKIN_PACKED_UNIT_VEC_SCALE: f32 = 127.0;

pub const SKIN_PACKED_UNIT_VEC_BIAS: f32 = 127.5;

pub const SKIN_DUAL_UNIT_VEC_BIAS: f32 = f32::from_bits(0x42fe_0000);


pub const SKIN_UNIT_VEC_W_BIAS: f32 = f32::from_bits(0xc340_0000);


pub const SKIN_UNIT_VEC_DECODE: f32 = 127.0 * 255.0;

pub const SKIN_BLEND_WEIGHT_SCALE: f64 = f64::from_bits(0x3EF0_0000_0000_0000);

pub const SKIN_BLEND_WEIGHT_ONE: f64 = 1.0;

pub const SKIN_WEIGHTED_BUCKET_EXTRAS: [u8; 4] = [0, 1, 2, 3];

#[must_use]
pub fn skin_packed_transform_point(p: [f32; 3], esi: &[f32; 16]) -> [f32; 3] {
    [
        p[0] * esi[0] + p[1] * esi[4] + p[2] * esi[8] + esi[12],
        p[0] * esi[1] + p[1] * esi[5] + p[2] * esi[9] + esi[13],
        p[0] * esi[2] + p[1] * esi[6] + p[2] * esi[10] + esi[14],
    ]
}

#[must_use]
pub fn skin_unpack_unit_vec(packed: u32) -> [f32; 3] {
    let b = packed.to_le_bytes();
    let scale = (f32::from(b[3]) - SKIN_UNIT_VEC_W_BIAS) / SKIN_UNIT_VEC_DECODE;
    [
        (f32::from(b[0]) - SKIN_DUAL_UNIT_VEC_BIAS) * scale,
        (f32::from(b[1]) - SKIN_DUAL_UNIT_VEC_BIAS) * scale,
        (f32::from(b[2]) - SKIN_DUAL_UNIT_VEC_BIAS) * scale,
    ]
}


#[must_use]
pub fn skin_blend_weight(raw: u16) -> f32 {
    (raw as f32) * (SKIN_BLEND_WEIGHT_SCALE as f32)
}

#[must_use]
pub fn skin_packed_mad_extras(
    dest: [f32; 3],
    p: [f32; 3],
    extras: &[(&[f32; 16], u16)],
) -> [f32; 3] {
    let mut wsum = 0.0f32;
    let mut extra = [0.0f32; 3];
    for &(mat, raw) in extras {
        let w = skin_blend_weight(raw);
        wsum += w;
        let t = skin_packed_transform_point(p, mat);
        extra[0] += w * t[0];
        extra[1] += w * t[1];
        extra[2] += w * t[2];
    }
    let rem = (SKIN_BLEND_WEIGHT_ONE as f32) - wsum;
    [
        rem * dest[0] + extra[0],
        rem * dest[1] + extra[1],
        rem * dest[2] + extra[2],
    ]
}

#[must_use]
pub fn skin_packed_weighted_point(
    p: [f32; 3],
    primary: &[f32; 16],
    extras: &[(&[f32; 16], u16)],
) -> [f32; 3] {
    skin_packed_mad_extras(skin_packed_transform_point(p, primary), p, extras)
}

#[must_use]

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PreSkinSummary {
    pub surface_count: u32,

    pub skinned_vert_count: u32,

    pub bytes: u32,

    pub local_overflow: bool,

    pub frame_overflow: bool,
}

#[must_use]
pub fn scene_ent_surface_hidden(part_bits: &[u32; 6], hide: &[u32; 6], bone_base: u32) -> bool {
    anim_iw4::surface_hidden(part_bits, hide, bone_base)
}

pub fn pre_skin_scene_ent(
    models: &[PreSkinModel<'_>],
    hide: &[u32; 6],
    frame_bytes_used: u32,
    mut emit: impl FnMut(SceneEntSkinEntry),
) -> PreSkinSummary {
    let mut out = PreSkinSummary::default();
    let mut bone_base = 0u32;
    for (model_index, model) in models.iter().enumerate() {
        if model.lod < 0 {
            bone_base = bone_base.saturating_add(u32::from(model.bone_count));
            continue;
        }
        out.surface_count = out
            .surface_count
            .saturating_add(model.surfaces.len() as u32);
        for (surface_index, surface) in model.surfaces.iter().enumerate() {
            let hidden = scene_ent_surface_hidden(&surface.part_bits, hide, bone_base);

            let overflowed = out.bytes >= SCENE_ENT_SKIN_LOCAL_BYTES;
            if overflowed {
                out.local_overflow = true;
            }
            let (tag, bytes) = if hidden || overflowed {
                (SCENE_ENT_SKIN_HIDDEN_TAG, SCENE_ENT_SKIN_HIDDEN_BYTES)
            } else if surface.deformed {
                let base = out.skinned_vert_count;
                out.skinned_vert_count = out
                    .skinned_vert_count
                    .saturating_add(u32::from(surface.vert_count));
                (
                    i32::try_from(base).unwrap_or(i32::MAX),
                    SCENE_ENT_SKIN_ENTRY_BYTES,
                )
            } else {
                let lists = surface.vert_list_count;
                (
                    SCENE_ENT_SKIN_HIDDEN_TAG
                        .saturating_sub(i32::try_from(lists).unwrap_or(i32::MAX)),
                    SCENE_ENT_SKIN_ENTRY_BYTES
                        .saturating_add(lists.saturating_mul(SCENE_ENT_SKIN_PLACEMENT_BYTES)),
                )
            };
            out.bytes = out.bytes.saturating_add(bytes);
            emit(SceneEntSkinEntry {
                model: model_index as u16,
                surface: surface_index as u16,
                tag,
                bone_base: bone_base as u8,
                bone_count: model.bone_count,
                bytes,
            });
        }
        bone_base = bone_base.saturating_add(u32::from(model.bone_count));
    }
    if frame_bytes_used.saturating_add(out.bytes) > SCENE_ENT_SKIN_FRAME_BYTES {
        out.frame_overflow = true;
        out.surface_count = 0;
    }
    out
}

#[must_use]
pub fn scene_dobj_gate_skin_begin(gate: &mut u32) -> bool {
    if *gate >= SCENE_DOBJ_GATE_SKINNED_BASE {
        return false;
    }
    if *gate == SCENE_DOBJ_GATE_BOUNDED {
        *gate = SCENE_DOBJ_GATE_SKINNING;
        true
    } else {
        false
    }
}

pub fn scene_dobj_gate_skinned(gate: &mut u32, surface_count: u32) {
    *gate = surface_count.saturating_add(SCENE_DOBJ_GATE_SKINNED_BASE);
}

pub const SCENE_DOBJ_GATE_SKINNED_BASE: u32 = 4;

#[must_use]
pub fn scene_dobj_surface_count(gate: u32) -> Option<u32> {
    gate.checked_sub(SCENE_DOBJ_GATE_SKINNED_BASE)
}
