use crate::accumulate::LIGHT_GRID_COLORS_BYTE_COUNT;

pub const MODEL_LIGHTING_TILE_DIM: usize = 4;

pub const MODEL_LIGHTING_TILE_TEXELS: usize = 64;

pub const MODEL_LIGHTING_TILE_BYTES: usize = MODEL_LIGHTING_TILE_TEXELS * 4;

pub const LIGHT_GRID_EXPAND_SHELL_TO_TEXEL: [u8; MODEL_LIGHTING_TILE_TEXELS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 0, 3, 21, 22, 12, 15,
    23, 24, 25, 26, 27, 28, 29, 30, 31, 32, 40, 43, 33, 34, 52, 55, 35, 36, 37, 38, 39, 40, 41, 42,
    43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55,
];

pub const LIGHT_GRID_COMPRESS_DIRS: [usize; 8] = [0, 3, 12, 15, 40, 43, 52, 55];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLightingExpandPitch {
    pub row_pitch: i32,

    pub slice_minus_3_rows: i32,
}

pub const MODEL_LIGHTING_COORD_BIAS: f64 = 2.0;

pub const MODEL_LIGHTING_INV_ATLAS_WIDTH: f64 = 0.00390625;

pub const MODEL_LIGHTING_VOLUME_W: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLightingPackedCoords {
    pub bytes: [u8; 4],
}

#[inline]
pub const fn model_lighting_entry_from_handle(handle: u16) -> Option<u16> {
    handle.checked_sub(1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelLightingCoords {
    pub u: f32,
    pub v: f32,
    pub w: f32,
    pub q: f32,
}

impl ModelLightingCoords {
    #[inline]
    pub const fn as_array(self) -> [f32; 4] {
        [self.u, self.v, self.w, self.q]
    }
}

pub fn model_lighting_coords_from_handle(
    handle: u16,
    inv_image_height: f32,
) -> Option<ModelLightingCoords> {
    let entry = u32::from(model_lighting_entry_from_handle(handle)?);
    let u = ((entry & 0x3f) * 4) as f32 + (MODEL_LIGHTING_COORD_BIAS as f32);
    let v = ((entry >> 4) & 0xffff_fffc) as f32 + (MODEL_LIGHTING_COORD_BIAS as f32);
    Some(ModelLightingCoords {
        u: u * (MODEL_LIGHTING_INV_ATLAS_WIDTH as f32),
        v: v * inv_image_height,
        w: MODEL_LIGHTING_VOLUME_W,
        q: 1.0,
    })
}

#[inline]
pub fn model_lighting_inv_image_height(image_height: u32) -> Option<f32> {
    if image_height == 0 {
        None
    } else {
        Some(1.0 / (image_height as f32))
    }
}

pub const MODEL_LIGHTING_ATLAS_WIDTH: u32 = 256;

pub const MODEL_LIGHTING_ATLAS_DEPTH: u32 = 4;

pub const MODEL_LIGHTING_SMODEL_ENTRY_LIMIT_FLOOR: u32 = 0x800;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLightingAtlasDims {
    pub max_client_views: u32,

    pub xmodel_entry_limit: u32,

    pub smodel_entry_limit: u32,

    pub total_entry_limit: u32,

    pub image_height: u32,
}

pub fn model_lighting_atlas_dims(
    max_client_views: u32,
    static_slots: u32,
) -> Option<ModelLightingAtlasDims> {
    if max_client_views == 0 {
        return None;
    }
    let xmodel_entry_limit = max_client_views.checked_mul(1024)?;
    // Entry zero remains reserved. Static tiles never move while the world
    // is installed; the dynamic cache owns an independent tail.
    let static_required = static_slots
        .checked_add(1)?
        .max(MODEL_LIGHTING_SMODEL_ENTRY_LIMIT_FLOOR);
    let total_entry_limit = xmodel_entry_limit
        .checked_add(static_required)?
        .checked_next_power_of_two()?;
    if total_entry_limit > u16::MAX as u32 {
        return None;
    }
    Some(ModelLightingAtlasDims {
        max_client_views,
        xmodel_entry_limit,
        smodel_entry_limit: total_entry_limit - xmodel_entry_limit,
        total_entry_limit,
        image_height: total_entry_limit / 16,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLightingCapExceeded {
    pub lit_slots: u32,
    pub smodel_entry_limit: u32,
    pub max_client_views: u32,
}

pub const CONST_SRC_CODE_BASE_LIGHTING_COORDS: u8 = 0x3A;

pub const TEXTURE_SRC_CODE_MODEL_LIGHTING: u8 = 0x3;

pub const TEXTURE_SRC_CODE_LIGHT_ATTENUATION: u8 = 0xD;

pub const MODEL_LIGHTING_LOOKUP_SCALE_U: f32 = 0.005859375;

pub const MODEL_LIGHTING_LOOKUP_SCALE_V_FACTOR: f64 = 1.5;

pub const MODEL_LIGHTING_LOOKUP_SCALE_W: f32 = 0.375;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelLightingLookupScale {
    pub u: f32,
    pub v: f32,
    pub w: f32,
    pub q: f32,
}

impl ModelLightingLookupScale {
    #[inline]
    pub const fn as_array(self) -> [f32; 4] {
        [self.u, self.v, self.w, self.q]
    }
}

pub fn model_lighting_lookup_scale(inv_image_height: f32) -> ModelLightingLookupScale {
    ModelLightingLookupScale {
        u: MODEL_LIGHTING_LOOKUP_SCALE_U,
        v: (MODEL_LIGHTING_LOOKUP_SCALE_V_FACTOR as f32) * inv_image_height,
        w: MODEL_LIGHTING_LOOKUP_SCALE_W,
        q: 0.0,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelLightingTileIndex {
    pub raw: u16,
}

impl ModelLightingTileIndex {
    #[inline]
    pub const fn from_raw(raw: u16) -> Self {
        Self { raw }
    }

    #[inline]
    pub const fn from_handle(handle: u16) -> Option<Self> {
        if handle == 0 {
            None
        } else {
            Some(Self {
                raw: handle.wrapping_sub(1),
            })
        }
    }

    #[inline]
    pub const fn low6(self) -> u16 {
        self.raw & 0x3f
    }

    #[inline]
    pub const fn high_aligned(self) -> u16 {
        (self.raw >> 4) & 0xfffc
    }

    #[inline]
    pub const fn tile_x(self) -> u32 {
        self.low6() as u32
    }

    #[inline]
    pub const fn tile_y(self) -> u32 {
        (self.raw as u32) >> 6
    }

    #[inline]
    pub const fn texel_origin(self) -> (u32, u32) {
        (
            self.tile_x() * (MODEL_LIGHTING_TILE_DIM as u32),
            self.tile_y() * (MODEL_LIGHTING_TILE_DIM as u32),
        )
    }

    #[inline]
    pub const fn byte_offset(self, row_pitch: i32) -> i32 {
        row_pitch
            .wrapping_mul(self.high_aligned() as i32)
            .wrapping_add((self.low6() as i32).wrapping_mul(0x10))
    }
}

pub fn light_grid_expand_shell_to_tile_rgba(colors: &[u8], alpha: u8, out: &mut [u8]) -> bool {
    if colors.len() < LIGHT_GRID_COLORS_BYTE_COUNT || out.len() < MODEL_LIGHTING_TILE_BYTES {
        return false;
    }
    for (texel, &dir) in LIGHT_GRID_EXPAND_SHELL_TO_TEXEL.iter().enumerate() {
        let src = (dir as usize) * 3;
        let dst = texel * 4;
        out[dst] = colors[src];
        out[dst + 1] = colors[src + 1];
        out[dst + 2] = colors[src + 2];
        out[dst + 3] = alpha;
    }
    true
}

pub type ModelLightingTileRgba =
    [[[[u8; 4]; MODEL_LIGHTING_TILE_DIM]; MODEL_LIGHTING_TILE_DIM]; MODEL_LIGHTING_TILE_DIM];
