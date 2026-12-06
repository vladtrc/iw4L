use super::codes::*;
use asset_material::{
    REFERENCE_CODE_CONSTANTS as IW4_CODE_CONST, REFERENCE_CODE_TEXTURES as IW4_CODE_TEXTURE,
    REFERENCE_TECHNIQUE_COUNT as IW4_TECHNIQUE_TYPE_COUNT,
    REFERENCE_TECHNIQUE_NAMES as IW4_TECHNIQUE_TYPE_NAMES, build_reference_code_remap,
    reference_code_bytes_eq,
};

pub const IW5_TECHNIQUE_TYPE_COUNT: usize = 54;

pub const IW5_TECHNIQUE_TYPE_NAMES: [&str; IW5_TECHNIQUE_TYPE_COUNT] = [
    "depth prepass",
    "build floatz",
    "build shadowmap depth",
    "build shadowmap color",
    "unlit",
    "emissive",
    "emissive dfog",
    "emissive shadow",
    "emissive shadow dfog",
    "lit",
    "lit dfog",
    "lit sun",
    "lit sun dfog",
    "lit sun shadow",
    "lit sun shadow dfog",
    "lit spot",
    "lit spot dfog",
    "lit spot shadow",
    "lit spot shadow dfog",
    "lit spot shadow cucoloris",
    "lit spot shadow cucoloris dfog",
    "lit omni",
    "lit omni dfog",
    "lit omni shadow",
    "lit omni shadow dfog",
    "lit instanced",
    "lit instanced dfog",
    "lit instanced sun",
    "lit instanced sun dfog",
    "lit instanced sun shadow",
    "lit instanced sun shadow dfog",
    "lit instanced spot",
    "lit instanced spot dfog",
    "lit instanced spot shadow",
    "lit instanced spot shadow dfog",
    "lit instanced spot shadow cucoloris",
    "lit instanced spot shadow cucoloris dfog",
    "lit instanced omni",
    "lit instanced omni dfog",
    "lit instanced omni shadow",
    "lit instanced omni shadow dfog",
    "light spot",
    "light omni",
    "light spot shadow",
    "light spot shadow cucoloris",
    "fakelight normal",
    "fakelight view",
    "sunlight preview",
    "case texture",
    "solid wireframe",
    "shaded wireframe",
    "thermal",
    "debug bumpmap",
    "debug bumpmap instanced",
];

const fn iw5_name_match_table() -> [Option<u8>; IW5_TECHNIQUE_TYPE_COUNT] {
    let mut out = [None; IW5_TECHNIQUE_TYPE_COUNT];
    let mut i = 0;
    while i < IW5_TECHNIQUE_TYPE_COUNT {
        let name = IW5_TECHNIQUE_TYPE_NAMES[i].as_bytes();
        let mut j = 0;
        while j < IW4_TECHNIQUE_TYPE_COUNT {
            if reference_code_bytes_eq(name, IW4_TECHNIQUE_TYPE_NAMES[j].as_bytes()) {
                out[i] = Some(j as u8);
                break;
            }
            j += 1;
        }
        i += 1;
    }
    out
}

pub const IW5_NAME_MATCH_IW4_SLOT: [Option<u8>; IW5_TECHNIQUE_TYPE_COUNT] = iw5_name_match_table();

pub const STATE_BITS_ENTRY_UNUSED: u8 = 0xFF;

pub fn iw5_slot_to_iw4(iw5_slot: usize) -> Option<usize> {
    IW5_NAME_MATCH_IW4_SLOT
        .get(iw5_slot)
        .copied()
        .flatten()
        .map(usize::from)
}

pub fn leftover_iw5_slots() -> impl Iterator<Item = (usize, &'static str)> {
    IW5_NAME_MATCH_IW4_SLOT
        .iter()
        .enumerate()
        .filter_map(|(slot, mapped)| {
            mapped
                .is_none()
                .then_some((slot, IW5_TECHNIQUE_TYPE_NAMES[slot]))
        })
}

#[must_use]
pub fn iw4_slot_to_iw5(iw4_slot: usize) -> Option<usize> {
    let want = u8::try_from(iw4_slot).ok()?;
    IW5_NAME_MATCH_IW4_SLOT
        .iter()
        .position(|mapped| *mapped == Some(want))
}

#[must_use]
pub fn remap_shader_arg_type(iw5_type: u16) -> Option<u16> {
    use asset_iw4::size::mtl_arg as iw4;
    use ext_iw5_fastfile::size::mtl_arg as iw5;
    Some(match iw5_type {
        x if x == iw5::MATERIAL_VERTEX_CONST => iw4::MATERIAL_VERTEX_CONST,
        x if x == iw5::LITERAL_VERTEX_CONST => iw4::LITERAL_VERTEX_CONST,
        x if x == iw5::MATERIAL_VERTEX_SAMPLER => return None,
        x if x == iw5::MATERIAL_PIXEL_SAMPLER => iw4::MATERIAL_PIXEL_SAMPLER,
        x if x == iw5::CODE_VERTEX_CONST => iw4::CODE_VERTEX_CONST,
        x if x == iw5::CODE_PIXEL_SAMPLER => iw4::CODE_PIXEL_SAMPLER,
        x if x == iw5::CODE_PIXEL_CONST => iw4::CODE_PIXEL_CONST,
        x if x == iw5::MATERIAL_PIXEL_CONST => iw4::MATERIAL_PIXEL_CONST,
        x if x == iw5::LITERAL_PIXEL_CONST => iw4::LITERAL_PIXEL_CONST,
        _ => return None,
    })
}

// IW5 preserves the reference bank's order, inserting family-only codes
// between these runs. Unmapped positions intentionally remain None.
const IW5_TO_IW4_CODE_CONST: [Option<u16>; 0x8c] = build_reference_code_remap(
    IW4_CODE_CONST,
    &[
        (0x00, 0x07, 0), // through GAMETIME
        (0x08, 0x16, 5), // eye offset, saturation and SSAO inserted
        (0x17, 0x39, 6), // render source size inserted
        (0x3a, 0x83, 8), // thermal and playlist parameters inserted
    ],
);

const IW5_TO_IW4_CODE_TEXTURE: [Option<u16>; 0x1e] = build_reference_code_remap(
    IW4_CODE_TEXTURE,
    &[
        (0x00, 0x0d, 0),
        (0x0e, 0x19, 1), // LIGHT_CUCOLORIS inserted; ALTERNATE_SCENE not present
    ],
);

#[must_use]
pub fn remap_code_const_index(iw5: u16) -> Option<u16> {
    IW5_TO_IW4_CODE_CONST
        .get(usize::from(iw5))
        .copied()
        .flatten()
}

#[must_use]
pub fn leftover_iw5_code_bank(iw5: u16) -> Option<u16> {
    match iw5 {
        IW5_CODE_EYEOFFSET
        | IW5_CODE_COLOR_SATURATION_R
        | IW5_CODE_COLOR_SATURATION_G
        | IW5_CODE_COLOR_SATURATION_B => Some(LEFTOVER_IW5_CODE_BASE.checked_add(iw5)?),
        _ => None,
    }
}

#[must_use]
pub fn remap_code_texture_index(iw5: u32) -> Option<u32> {
    let index = u16::try_from(iw5).ok()?;
    IW5_TO_IW4_CODE_TEXTURE
        .get(usize::from(index))
        .copied()
        .flatten()
        .map(u32::from)
}

#[must_use]
pub fn remap_occupancy_bits(iw5: u64) -> u64 {
    let mut out = 0u64;
    for iw5_slot in 0..IW5_TECHNIQUE_TYPE_COUNT {
        if iw5 & (1u64 << iw5_slot) == 0 {
            continue;
        }
        if let Some(iw4_slot) = iw5_slot_to_iw4(iw5_slot) {
            out |= 1u64 << iw4_slot;
        }
    }
    out
}

#[must_use]
pub fn remap_pass_count_by_slot(
    iw5: &[u8; IW5_TECHNIQUE_TYPE_COUNT],
) -> [u8; IW4_TECHNIQUE_TYPE_COUNT] {
    let mut out = [0u8; IW4_TECHNIQUE_TYPE_COUNT];
    for (iw5_slot, mapped) in IW5_NAME_MATCH_IW4_SLOT.iter().enumerate() {
        if let Some(iw4_slot) = *mapped {
            out[usize::from(iw4_slot)] = iw5[iw5_slot];
        }
    }
    out
}

#[must_use]
pub fn remap_technique_flags_by_slot(
    iw5: &[u16; IW5_TECHNIQUE_TYPE_COUNT],
) -> [u16; IW4_TECHNIQUE_TYPE_COUNT] {
    let mut out = [0u16; IW4_TECHNIQUE_TYPE_COUNT];
    for (iw5_slot, mapped) in IW5_NAME_MATCH_IW4_SLOT.iter().enumerate() {
        if let Some(iw4_slot) = *mapped {
            out[usize::from(iw4_slot)] = iw5[iw5_slot];
        }
    }
    out
}

pub fn remap_state_bits_entry(
    iw5: &[u8; IW5_TECHNIQUE_TYPE_COUNT],
) -> [u8; IW4_TECHNIQUE_TYPE_COUNT] {
    let mut out = [STATE_BITS_ENTRY_UNUSED; IW4_TECHNIQUE_TYPE_COUNT];
    for (iw5_slot, mapped) in IW5_NAME_MATCH_IW4_SLOT.iter().enumerate() {
        if let Some(iw4_slot) = *mapped {
            out[usize::from(iw4_slot)] = iw5[iw5_slot];
        }
    }
    out
}

pub fn leftover_selector_census<'a>(
    entries: impl Iterator<Item = &'a [u8; IW5_TECHNIQUE_TYPE_COUNT]>,
) -> Option<String> {
    let mut mats = 0u32;
    let mut leftover_sel = 0u32;
    let mut slot_hits = [0u32; IW5_TECHNIQUE_TYPE_COUNT];
    for raw in entries {
        mats = mats.saturating_add(1);
        for (slot, _) in leftover_iw5_slots() {
            if raw[slot] != STATE_BITS_ENTRY_UNUSED {
                leftover_sel = leftover_sel.saturating_add(1);
                slot_hits[slot] = slot_hits[slot].saturating_add(1);
            }
        }
    }
    if mats == 0 {
        return None;
    }
    let mut slots = String::new();
    for (slot, name) in leftover_iw5_slots() {
        if slot_hits[slot] == 0 {
            continue;
        }
        if !slots.is_empty() {
            slots.push(',');
        }
        slots.push_str(&format!("{slot}:{name}={}", slot_hits[slot]));
    }
    if slots.is_empty() {
        slots.push_str("none");
    }
    Some(format!(
        "mats={mats} leftover_sel={leftover_sel} occupied={slots}"
    ))
}
