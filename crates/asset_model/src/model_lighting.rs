use asset_transport::cooked_bundle::{CookedBundle, CookedRows};
use fastfile_iw4::{GfxLightGridGeometry, GfxWorldGeometry, ZoneStream};
use lighting_iw4::{
    GFX_STATIC_MODEL_INST_SIZE, GfxLightGridEntry, LIGHT_GRID_ATPOINT_EMPTY_PRIMARY,
    LIGHT_GRID_COLORS_BYTE_COUNT, LIGHT_GRID_ROW_ABSENT, LIGHT_GRID_ROW_HEADER_SIZE,
    LightGridAtPointEmptyGate, LightGridAtPointPath, LightGridEntryQuad, LightGridLookupCorner,
    LightGridPickCorner, LightGridRowHeader, MODEL_LIGHTING_TILE_BYTES, light_grid_at_row_last_column,
    light_grid_atapoint_return_primary, light_grid_atapoint_select_path, light_grid_axis_lerps,
    light_grid_column_before_row_start_quad, light_grid_compress_colors,
    light_grid_corner_needs_trace, light_grid_corner_weight_keeps_entry, light_grid_corner_weights,
    light_grid_default_colors_index, light_grid_empty_run_entry_quad,
    light_grid_expand_shell_to_tile_rgba, light_grid_fixed_point_blend_weights,
    light_grid_isvalid_sample, light_grid_lookup_accumulate_corners,
    light_grid_lookup_remap_primary, light_grid_pick_default_grid_entry,
    light_grid_pick_merge_entry_quads, light_grid_pick_primary_from_corners,
    light_grid_pick_row_rle_cells, light_grid_primary_light_sun_band,
    light_grid_rle_advance_to_column, light_grid_row_contains_cell, light_grid_sample_cell,
    light_grid_solid_run_entry_quad, light_grid_solid_run_z_base, lighting_origin_from_inst_bytes,
};

type ShPacker = Option<fn(&[[f32; 3]; 9]) -> [[f32; 4]; 3]>;

#[derive(Clone, Copy, Debug)]
pub struct DecodedGridColors {
    pub directional: [[f32; 3]; 56],
    pub coefficients: Option<[[f32; 3]; 9]>,
}
#[derive(Debug)]
pub struct LightGridCodec {
    pub id: &'static str,
    pub row_bytes: usize,
    pub linear_blend: bool,
    pub baked_visibility: bool,
    pub transparent_interior: bool,
    pub supports_palette: bool,
    pub texel_decode_scale: f32,
    pub reflection_probe_alpha_weight: f32,
    pub decode: fn(&[u8]) -> Option<DecodedGridColors>,
    pub quantize: fn(f32) -> u8,
    pub pack_sh: ShPacker,
}
pub const RGB8_LIGHT_GRID_CODEC: LightGridCodec = LightGridCodec {
    id: "rgb8-reference",
    row_bytes: LIGHT_GRID_COLORS_BYTE_COUNT,
    linear_blend: false,
    baked_visibility: false,
    transparent_interior: false,
    supports_palette: false,
    texel_decode_scale: core::f32::consts::FRAC_1_SQRT_2 / 2.0,
    reflection_probe_alpha_weight: 0.0,
    decode: |_| None,
    quantize: |value| value.clamp(0.0, 255.0) as u8,
    pack_sh: None,
};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct OwnedLightGrid {
    pub mins: [u16; 3],
    pub maxs: [u16; 3],
    pub row_axis: usize,
    pub col_axis: usize,
    pub color_count: u32,

    pub has_light_regions: bool,

    pub sun_primary_light_index: u32,
    pub row_data_start: CookedRows<u8>,
    pub raw_row_data: CookedRows<u8>,
    pub entries: CookedRows<u8>,
    pub colors: CookedRows<u8>,
    #[serde(with = "cooked_codec")]
    pub codec: &'static LightGridCodec,
    pub hero_lights: Vec<lighting_iw4::HeroOnlyLight>,
}

impl OwnedLightGrid {
    pub fn view(&self) -> GridView<'_> {
        GridView {
            mins: self.mins,
            maxs: self.maxs,
            row_axis: self.row_axis,
            col_axis: self.col_axis,
            has_light_regions: self.has_light_regions,
            sun_primary_light_index: self.sun_primary_light_index,
            row_data_start: &self.row_data_start,
            raw_row_data: &self.raw_row_data,
            entries: &self.entries,
            colors: &self.colors,
            codec: self.codec,
            color_count: self.color_count,
        }
    }

    /// Persist the native grid as independent mapped sections. The metadata
    /// is self-contained; opening it needs no ZoneStream or pointer fixups.
    pub fn open_cooked(key: &str) -> Option<Self> {
        let bundle = std::sync::Arc::new(CookedBundle::open_cached("light_grid", key, 1)?);
        let meta = bundle.section(1)?;
        let [mins0, mins1, mins2, maxs0, maxs1, maxs2, row_axis, col_axis,
            color_count, regions, sun] = <[u32; 11]>::try_from(
            meta.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
                .collect::<Vec<_>>()
        ).ok()?;
        if meta.len() != 44 || row_axis > 2 || col_axis > 2 || regions > 1 {
            return None;
        }
        let mins = [u16::try_from(mins0).ok()?, u16::try_from(mins1).ok()?, u16::try_from(mins2).ok()?];
        let maxs = [u16::try_from(maxs0).ok()?, u16::try_from(maxs1).ok()?, u16::try_from(maxs2).ok()?];
        let rows = |id| CookedRows::<u8>::from_section(bundle.clone(), id);
        let row_data_start = rows(2)?;
        let raw_row_data = rows(3)?;
        let entries = rows(4)?;
        let colors = rows(5)?;
        if row_data_start.len() % 2 != 0 || entries.len() % 4 != 0
            || colors.len() != (color_count as usize).checked_mul(LIGHT_GRID_COLORS_BYTE_COUNT)?
        {
            return None;
        }
        let hero = bundle.section(6)?;
        if hero.len() % 56 != 0 {
            return None;
        }
        let hero_lights = hero.chunks_exact(56)
            .map(lighting_iw4::HeroOnlyLight::from_le_bytes)
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            mins, maxs, row_axis: row_axis as usize, col_axis: col_axis as usize,
            color_count, has_light_regions: regions != 0, sun_primary_light_index: sun,
            row_data_start, raw_row_data, entries, colors,
            codec: &RGB8_LIGHT_GRID_CODEC, hero_lights,
        })
    }

    pub fn from_stream_cached(
        stream: &ZoneStream<'_>, grid: GfxLightGridGeometry, source: &std::path::Path,
    ) -> Option<Self> {
        let key = (|| {
            let meta = std::fs::metadata(source).ok()?;
            let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
            Some(asset_transport::cooked_vault::cooked_cas_key("light_grid", &[
                source.to_string_lossy().as_bytes(), &meta.len().to_le_bytes(),
                &modified.as_nanos().to_le_bytes(),
            ]))
        })();
        if let Some(cached) = key.as_deref().and_then(Self::open_cooked) {
            return Some(cached);
        }
        let result = Self::from_stream(stream, grid)?;
        if let Some(key) = key {
            let meta: Vec<u8> = result.mins.into_iter().chain(result.maxs)
                .map(u32::from)
                .chain([result.row_axis as u32, result.col_axis as u32, result.color_count,
                    u32::from(result.has_light_regions), result.sun_primary_light_index])
                .flat_map(u32::to_le_bytes).collect();
            let hero = if grid.hero_light_count == 0 { &[][..] } else {
                stream.slice_at(grid.hero_lights?, 0, grid.hero_light_count.checked_mul(56)?).ok()?
            };
            let _ = CookedBundle::write_cached("light_grid", &key, 1, [
                (1, meta.as_slice()), (2, result.row_data_start.as_slice()),
                (3, result.raw_row_data.as_slice()), (4, result.entries.as_slice()),
                (5, result.colors.as_slice()), (6, hero),
            ]);
        }
        Some(result)
    }

    pub fn from_stream(stream: &ZoneStream<'_>, grid: GfxLightGridGeometry) -> Option<Self> {
        if grid.row_axis > 2 || grid.col_axis > 2 {
            return None;
        }
        let (Some(row_data_start), Some(raw_row_data), Some(entries), Some(colors)) = (
            grid.row_data_start,
            grid.raw_row_data,
            grid.entries,
            grid.colors,
        ) else {
            return None;
        };
        let row_data_start = stream
            .slice_at(row_data_start, 0, grid.row_count * 2)
            .ok()?
            .to_vec();
        let raw_row_data = stream
            .slice_at(raw_row_data, 0, grid.raw_row_data_size)
            .ok()?
            .to_vec();
        let entries = stream
            .slice_at(entries, 0, grid.entry_count * 4)
            .ok()?
            .to_vec();
        let colors = stream
            .slice_at(colors, 0, grid.color_count * LIGHT_GRID_COLORS_BYTE_COUNT)
            .ok()?
            .to_vec();
        let mut hero_lights = Vec::with_capacity(grid.hero_light_count);
        if grid.hero_light_count != 0 {
            let bytes = stream
                .slice_at(grid.hero_lights?, 0, grid.hero_light_count.checked_mul(56)?)
                .ok()?;
            for bytes in bytes.as_chunks::<56>().0 {
                hero_lights.push(lighting_iw4::HeroOnlyLight::from_le_bytes(bytes)?);
            }
        }
        Some(Self {
            hero_lights,
            mins: grid.mins,
            maxs: grid.maxs,
            row_axis: grid.row_axis as usize,
            col_axis: grid.col_axis as usize,
            color_count: grid.color_count as u32,
            has_light_regions: grid.has_light_regions,
            sun_primary_light_index: grid.sun_primary_light_index,
            row_data_start: row_data_start.into(),
            raw_row_data: raw_row_data.into(),
            entries: entries.into(),
            colors: colors.into(),
            codec: &RGB8_LIGHT_GRID_CODEC,
        })
    }
}

#[derive(Clone, Copy, Debug)]
pub struct GridView<'a> {
    pub mins: [u16; 3],
    pub maxs: [u16; 3],
    pub row_axis: usize,
    pub col_axis: usize,

    pub has_light_regions: bool,

    pub sun_primary_light_index: u32,

    pub row_data_start: &'a [u8],
    pub raw_row_data: &'a [u8],

    pub entries: &'a [u8],

    pub colors: &'a [u8],
    pub codec: &'static LightGridCodec,
    pub color_count: u32,
}

impl GridView<'_> {
    pub fn entry_at(&self, byte_offset: u32) -> Option<GfxLightGridEntry> {
        let start = byte_offset as usize;
        let bytes = self.entries.get(start..start.checked_add(4)?)?;
        Some(GfxLightGridEntry {
            colors_index: u16::from_le_bytes([bytes[0], bytes[1]]),
            primary_light_index: bytes[2],
            needs_trace: bytes[3],
        })
    }

    pub fn colors_row(&self, index: u32) -> Option<&[u8]> {
        if index >= self.color_count {
            return None;
        }
        let stride = self.codec.row_bytes;
        let start = (index as usize).checked_mul(stride)?;
        self.colors.get(start..start.checked_add(stride)?)
    }
}

enum RowRleOutcome {
    OutsideGrid,
    OutsideRow { clear_needs_trace: bool },
    Truncated,
    Quad(LightGridEntryQuad),
}

impl RowRleOutcome {
    fn quad(&self) -> Option<LightGridEntryQuad> {
        match self {
            RowRleOutcome::Quad(quad) => Some(*quad),
            RowRleOutcome::OutsideGrid => Some(LightGridEntryQuad {
                corners: [None; 4],
                clear_needs_trace: false,
            }),
            RowRleOutcome::OutsideRow { clear_needs_trace } => Some(LightGridEntryQuad {
                corners: [None; 4],
                clear_needs_trace: *clear_needs_trace,
            }),
            RowRleOutcome::Truncated => None,
        }
    }
}

fn row_rle(grid: &GridView<'_>, cell: [i32; 3]) -> RowRleOutcome {
    let min = u32::from(grid.mins[grid.row_axis]);
    let max = u32::from(grid.maxs[grid.row_axis]);
    let row = (cell[grid.row_axis] as u32).wrapping_sub(min);
    if max.wrapping_sub(min).wrapping_add(1) <= row {
        return RowRleOutcome::OutsideGrid;
    }

    let word_at = (row as usize).wrapping_mul(2);
    let Some(word) = grid.row_data_start.get(word_at..word_at.wrapping_add(2)) else {
        return RowRleOutcome::Truncated;
    };
    let row_start_dwords = u16::from_le_bytes([word[0], word[1]]);
    if row_start_dwords == LIGHT_GRID_ROW_ABSENT {
        return RowRleOutcome::OutsideGrid;
    }

    let Some(payload) = grid
        .raw_row_data
        .get(usize::from(row_start_dwords).wrapping_mul(4)..)
    else {
        return RowRleOutcome::Truncated;
    };
    let Some(header) = LightGridRowHeader::from_bytes(payload) else {
        return RowRleOutcome::Truncated;
    };

    let col = (cell[grid.col_axis] as u32).wrapping_sub(u32::from(header.col_start));
    let row_in_header = (cell[2] as u32).wrapping_sub(u32::from(header.row_start));
    if !light_grid_row_contains_cell(&header, col, row_in_header) {
        let column_fits = u32::from(header.col_count) >= col.wrapping_add(1);
        return RowRleOutcome::OutsideRow {
            clear_needs_trace: column_fits && (cell[2] as u32) < u32::from(header.row_start),
        };
    }
    if col == u32::MAX {
        let rle = &payload[LIGHT_GRID_ROW_HEADER_SIZE..];
        let wide_row = header.row_count > 0xff;
        return match light_grid_column_before_row_start_quad(
            header.entry_base,
            row_in_header,
            rle,
            wide_row,
        ) {
            Some(quad) => RowRleOutcome::Quad(quad),
            None => RowRleOutcome::Truncated,
        };
    }

    let rle = &payload[LIGHT_GRID_ROW_HEADER_SIZE..];
    let Some(cursor) =
        light_grid_rle_advance_to_column(rle, header.row_count, header.entry_base, col)
    else {
        return RowRleOutcome::Truncated;
    };

    let wide_row = header.row_count > 0xff;
    let stride = if cursor.run_increment == 0 {
        2
    } else {
        header.rle_stride()
    };
    let next_run = rle
        .get(cursor.run_offset.wrapping_add(stride)..)
        .filter(|run| !run.is_empty());
    let at_last_column = light_grid_at_row_last_column(cell[grid.col_axis] as u32, &header);

    let quad = if cursor.run_increment == 0 {
        light_grid_empty_run_entry_quad(&cursor, row_in_header, at_last_column, next_run, wide_row)
    } else {
        let run = &rle[cursor.run_offset..];
        let Some(z_base) = light_grid_solid_run_z_base(run, wide_row) else {
            return RowRleOutcome::Truncated;
        };
        light_grid_solid_run_entry_quad(
            &cursor,
            row_in_header,
            z_base,
            at_last_column,
            next_run,
            wide_row,
        )
    };
    match quad {
        Some(quad) => RowRleOutcome::Quad(quad),
        None => RowRleOutcome::Truncated,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedReason {
    UnmodelledRowBranch,

    TruncatedZoneData,

    NoLiveCorner,
}

#[derive(Clone, Debug)]
pub struct SampledLighting {
    pub live_corners: usize,
    pub weights: [f32; 8],
    pub path: LightGridAtPointPath,
    pub sample_count: u32,
    pub matching_primary: f32,
    pub traced_influence: f32,
    pub total: f32,
    pub picked_primary: u8,

    pub picked_before_remap: u8,

    pub corner_primaries: [Option<u8>; 8],

    pub needs_trace_flag: bool,

    pub corners_needing_sight: u8,

    pub corners_sight_cleared: u8,

    pub corners_sight_suppressed: u8,
    pub colors: [u8; LIGHT_GRID_COLORS_BYTE_COUNT],
    pub compressed: [u8; 3],
    pub tile: [u8; MODEL_LIGHTING_TILE_BYTES],
    pub lighting_sh: Option<[[f32; 4]; 3]>,
}

pub fn sample_light_grid(
    grid: &GridView<'_>,
    pos: [f32; 3],
) -> Result<SampledLighting, BlockedReason> {
    sample_light_grid_at(grid, pos, None, LIGHT_GRID_ATPOINT_EMPTY_PRIMARY, None, &[])
}

pub fn sample_light_grid_with_sight(
    grid: &GridView<'_>,
    pos: [f32; 3],
    sight_clear: Option<&dyn Fn([f32; 3], [f32; 3]) -> bool>,
) -> Result<SampledLighting, BlockedReason> {
    sample_light_grid_at(
        grid,
        pos,
        sight_clear,
        LIGHT_GRID_ATPOINT_EMPTY_PRIMARY,
        None,
        &[],
    )
}

pub fn sample_light_grid_with_hero_lights(
    grid: &GridView<'_>,
    pos: [f32; 3],
    lookup_fallback: u8,
    tweaks: Option<lighting_iw4::LightGridTweaks>,
    hero_lights: &[lighting_iw4::HeroOnlyLight],
) -> Result<SampledLighting, BlockedReason> {
    sample_light_grid_at(grid, pos, None, lookup_fallback, tweaks, hero_lights)
}

fn sample_light_grid_at(
    grid: &GridView<'_>,
    pos: [f32; 3],
    sight_clear: Option<&dyn Fn([f32; 3], [f32; 3]) -> bool>,
    lookup_fallback: u8,
    tweaks: Option<lighting_iw4::LightGridTweaks>,
    hero_lights: &[lighting_iw4::HeroOnlyLight],
) -> Result<SampledLighting, BlockedReason> {
    let cell = light_grid_sample_cell(pos);
    let lerps = light_grid_axis_lerps(pos, cell, grid.row_axis as u32, grid.col_axis as u32);
    let weights = light_grid_corner_weights(lerps);

    let Some(cells) = light_grid_pick_row_rle_cells(cell, grid.row_axis as u32) else {
        return Err(BlockedReason::TruncatedZoneData);
    };
    let low = row_rle(grid, cells.base);
    let high = row_rle(grid, cells.adjacent);
    let (Some(low_quad), Some(high_quad)) = (low.quad(), high.quad()) else {
        let truncated =
            matches!(low, RowRleOutcome::Truncated) || matches!(high, RowRleOutcome::Truncated);
        return Err(if truncated {
            BlockedReason::TruncatedZoneData
        } else {
            BlockedReason::UnmodelledRowBranch
        });
    };
    let needs_trace_flag = !(low_quad.clear_needs_trace || high_quad.clear_needs_trace);
    let slots = light_grid_pick_merge_entry_quads(low_quad, high_quad);

    let mut entries: [Option<GfxLightGridEntry>; 8] = [None; 8];
    for (i, slot) in slots.iter().enumerate() {
        if let Some(offset) = *slot {
            let Some(entry) = grid.entry_at(offset) else {
                return Err(BlockedReason::TruncatedZoneData);
            };
            entries[i] = Some(entry);
        }
    }

    let baked_visibility = grid.codec.baked_visibility;
    let mut corners_needing_sight = 0u8;
    let mut corners_sight_cleared = 0u8;
    let mut corners_sight_suppressed = 0u8;
    let corners: [LightGridPickCorner; 8] = core::array::from_fn(|i| {
        let entry = entries[i];
        let needs_trace = if baked_visibility {
            0
        } else {
            entry.map_or(0, |entry| entry.needs_trace)
        };
        let weight = weights[i];
        let asks = entry.is_some()
            && light_grid_corner_weight_keeps_entry(weight)
            && light_grid_corner_needs_trace(needs_trace, i as u32);
        let is_valid_if_traced = if !asks {
            false
        } else {
            corners_needing_sight = corners_needing_sight.saturating_add(1);
            let valid = match sight_clear {
                Some(clear) => light_grid_isvalid_sample(
                    cell,
                    i as u32,
                    grid.row_axis as u32,
                    grid.col_axis as u32,
                    pos,
                    clear,
                )
                .unwrap_or(false),

                None => false,
            };
            if valid {
                corners_sight_cleared = corners_sight_cleared.saturating_add(1);
            } else {
                corners_sight_suppressed = corners_sight_suppressed.saturating_add(1);
            }
            valid
        };
        LightGridPickCorner {
            primary_light: entry.map(|entry| entry.primary_light_index),
            needs_trace,
            weight,
            is_valid_if_traced,
        }
    });

    let sun_base = grid.sun_primary_light_index;
    let sun_band = light_grid_primary_light_sun_band(sun_base);
    let picked = light_grid_pick_primary_from_corners(&corners, sun_band);

    let selected_primary = light_grid_lookup_remap_primary(
        picked.primary_light,
        lookup_fallback,
        grid.has_light_regions && !baked_visibility,
        sun_base,
    );

    let live: Vec<LightGridLookupCorner> = (0..8)
        .filter(|&i| picked.entry_alive[i])
        .filter_map(|i| {
            entries[i].map(|entry| LightGridLookupCorner {
                colors_index: entry.colors_index,
                primary_light: entry.primary_light_index,
                weight: weights[i],

                trace_allows: false,
            })
        })
        .collect();

    let default_grid_entry =
        light_grid_pick_default_grid_entry(low_quad.clear_needs_trace, high_quad.clear_needs_trace);
    let (buckets, accum) = light_grid_lookup_accumulate_corners(&live, selected_primary, sun_band);
    let path = light_grid_atapoint_select_path(
        accum.count,
        LightGridAtPointEmptyGate {
            prefer_default_when_missing: false,
            fallback_colors_index: default_grid_entry,
            show_missing_light_grid: false,
            color_count: grid.color_count,
        },
    );

    let (colors, compressed, tile, lighting_sh) = if grid.codec.linear_blend {
        let mut rows = Vec::new();
        match path {
            LightGridAtPointPath::SetFromIndex => rows.push((u32::from(accum.indices[0]), 1.0)),
            LightGridAtPointPath::BlendAndSet => {
                if buckets.total == 0.0 {
                    return Err(BlockedReason::NoLiveCorner);
                }
                for i in 0..accum.count as usize {
                    rows.push((
                        u32::from(accum.indices[i]),
                        accum.weights[i] / buckets.total,
                    ));
                }
            }
            LightGridAtPointPath::MissingUseIndex => rows.push((default_grid_entry, 1.0)),
            LightGridAtPointPath::SetDefault => rows.push((
                light_grid_default_colors_index(grid.color_count)
                    .ok_or(BlockedReason::TruncatedZoneData)?,
                1.0,
            )),
        }
        let mut linear = [[0.0; 3]; 56];
        let mut blended_coefficients = [[0.0; 3]; 9];
        for (index, weight) in rows {
            let row = grid
                .colors_row(index)
                .ok_or(BlockedReason::TruncatedZoneData)?;
            let decoded = (grid.codec.decode)(row).ok_or(BlockedReason::TruncatedZoneData)?;
            if let Some(coefficients) = decoded.coefficients {
                for (out, value) in blended_coefficients.iter_mut().zip(coefficients) {
                    for c in 0..3 {
                        out[c] += value[c] * weight;
                    }
                }
            } else if grid.codec.pack_sh.is_some() {
                return Err(BlockedReason::TruncatedZoneData);
            }
            for (out, value) in linear.iter_mut().zip(decoded.directional) {
                for c in 0..3 {
                    out[c] += value[c] * weight;
                }
            }
        }
        let tile = linear_light_grid_tile(&linear, 0xff, grid.codec);

        let mut colors = [0u8; LIGHT_GRID_COLORS_BYTE_COUNT];
        for (out, value) in colors.as_chunks_mut::<3>().0.iter_mut().zip(linear) {
            out.copy_from_slice(&value.map(|value| (grid.codec.quantize)(value)));
        }
        let compressed =
            light_grid_compress_colors(&colors, 0xff).ok_or(BlockedReason::TruncatedZoneData)?;
        let lighting_sh = grid.codec.pack_sh.map(|pack| pack(&blended_coefficients));
        (colors, compressed, tile, lighting_sh)
    } else {
        let mut colors = [0u8; LIGHT_GRID_COLORS_BYTE_COUNT];
        match path {
            LightGridAtPointPath::SetFromIndex => {
                let Some(row) = grid.colors_row(u32::from(accum.indices[0])) else {
                    return Err(BlockedReason::TruncatedZoneData);
                };
                colors.copy_from_slice(row);
            }
            LightGridAtPointPath::BlendAndSet => {
                let count = accum.count as usize;
                let mut rows: Vec<&[u8]> = Vec::with_capacity(count);
                for &index in &accum.indices[..count] {
                    let Some(row) = grid.colors_row(u32::from(index)) else {
                        return Err(BlockedReason::TruncatedZoneData);
                    };
                    rows.push(row);
                }
                let mut fixed = [0u16; 8];
                let inverse = if buckets.total != 0.0 {
                    1.0 / buckets.total
                } else {
                    0.0
                };
                if light_grid_fixed_point_blend_weights(
                    &accum.weights[..count],
                    inverse,
                    &mut fixed,
                )
                .is_none()
                {
                    return Err(BlockedReason::NoLiveCorner);
                }
                if !lighting_iw4::light_grid_accumulate_colors_with_tweaks(
                    &rows,
                    &fixed[..count],
                    &mut colors,
                    tweaks,
                ) {
                    return Err(BlockedReason::TruncatedZoneData);
                }
            }
            LightGridAtPointPath::MissingUseIndex => {
                let Some(row) = grid.colors_row(default_grid_entry) else {
                    return Err(BlockedReason::TruncatedZoneData);
                };
                colors.copy_from_slice(row);
            }
            LightGridAtPointPath::SetDefault => {
                let Some(index) = light_grid_default_colors_index(grid.color_count) else {
                    return Err(BlockedReason::TruncatedZoneData);
                };
                let Some(row) = grid.colors_row(index) else {
                    return Err(BlockedReason::TruncatedZoneData);
                };
                colors.copy_from_slice(row);
            }
        }

        let single_index = match path {
            LightGridAtPointPath::SetFromIndex => Some(u32::from(accum.indices[0])),
            LightGridAtPointPath::MissingUseIndex => Some(default_grid_entry),
            _ => None,
        };
        let character_row = single_index
            .is_some_and(|index| Some(index) != light_grid_default_colors_index(grid.color_count));
        if character_row {
            lighting_iw4::add_hero_only_lights(&mut colors, pos, hero_lights);
        }
        if single_index.is_some()
            && let Some(tweaks) = tweaks.filter(|tweaks| tweaks.valid())
        {
            let mut accum = [0u16; lighting_iw4::LIGHT_GRID_COLORS_ACCUM_COUNT];
            lighting_iw4::light_grid_expand_colors(&colors, 256, &mut accum);
            tweaks.apply(&mut accum);
            lighting_iw4::light_grid_pack_colors(&accum, &mut colors);
        }
        if path == LightGridAtPointPath::BlendAndSet {
            lighting_iw4::add_hero_only_lights(&mut colors, pos, hero_lights);
        }
        let Some(compressed) = light_grid_compress_colors(&colors, 0xff) else {
            return Err(BlockedReason::TruncatedZoneData);
        };
        let mut tile = [0u8; MODEL_LIGHTING_TILE_BYTES];
        if !light_grid_expand_shell_to_tile_rgba(&colors, compressed.weight, &mut tile) {
            return Err(BlockedReason::TruncatedZoneData);
        }
        (colors, compressed, tile, None)
    };

    Ok(SampledLighting {
        live_corners: live.len(),
        weights,
        path,
        sample_count: accum.count,
        matching_primary: buckets.matching_primary,
        traced_influence: buckets.traced_influence,
        total: buckets.total,
        picked_primary: light_grid_atapoint_return_primary(path, selected_primary),
        picked_before_remap: picked.primary_light,
        corner_primaries: core::array::from_fn(|i| corners[i].primary_light),
        needs_trace_flag,
        corners_needing_sight,
        corners_sight_cleared,
        corners_sight_suppressed,
        colors,
        compressed: [compressed.r, compressed.g, compressed.b],
        tile,
        lighting_sh,
    })
}

pub fn model_lighting_texel_decode_scale(codec: &LightGridCodec) -> f32 {
    codec.texel_decode_scale
}

fn linear_light_grid_tile(
    linear: &[[f32; 3]; 56],
    alpha: u8,
    codec: &LightGridCodec,
) -> [u8; MODEL_LIGHTING_TILE_BYTES] {
    let mut ambient = [0.0; 3];
    for sample in linear {
        for c in 0..3 {
            ambient[c] += sample[c];
        }
    }
    let ambient = ambient.map(|v| v / 56.0);
    let mut tile = [0u8; MODEL_LIGHTING_TILE_BYTES];
    let mut shell = 0;
    for z in 0..4 {
        for y in 0..4 {
            for x in 0..4 {
                let interior = (1..3).contains(&x) && (1..3).contains(&y) && (1..3).contains(&z);
                let value = if interior {
                    if codec.transparent_interior {
                        [0.0; 3]
                    } else {
                        ambient
                    }
                } else {
                    let value = linear[shell];
                    shell += 1;
                    value
                };
                let offset = ((z * 4 + y) * 4 + x) * 4;
                tile[offset..offset + 3]
                    .copy_from_slice(&value.map(|value| (codec.quantize)(value)));
                tile[offset + 3] = if codec.transparent_interior && interior {
                    0
                } else {
                    alpha
                };
            }
        }
    }
    tile
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SmodelLightingSample {
    pub authored_slot: usize,
    pub lighting_origin: [f32; 3],

    #[serde(with = "lighting_bytes")]
    pub tile_rgba: [u8; MODEL_LIGHTING_TILE_BYTES],
    #[serde(with = "lighting_bytes")]
    pub colors: [u8; LIGHT_GRID_COLORS_BYTE_COUNT],

    pub packed_lighting: [u8; 4],
    pub path: LightGridAtPointPath,
    pub lighting_sh: Option<[[f32; 4]; 3]>,
    pub vertex_lighting: Option<std::sync::Arc<[Vec<[u8; 4]>; 4]>>,
}

pub fn grid_palette_lighting(
    grid: &GridView<'_>,
    index: u16,
    authored_slot: usize,
    lighting_origin: [f32; 3],
) -> Option<SmodelLightingSample> {
    if !grid.codec.supports_palette {
        return None;
    }
    let decoded = (grid.codec.decode)(grid.colors_row(u32::from(index))?)?;
    let coefficients = decoded.coefficients?;
    let linear = decoded.directional;
    let mut colors = [0u8; LIGHT_GRID_COLORS_BYTE_COUNT];
    for (out, value) in colors.as_chunks_mut::<3>().0.iter_mut().zip(linear) {
        out.copy_from_slice(&value.map(|value| (grid.codec.quantize)(value)));
    }
    let compressed = light_grid_compress_colors(&colors, 0xff)?;
    Some(SmodelLightingSample {
        authored_slot,
        lighting_origin,
        tile_rgba: linear_light_grid_tile(&linear, 0xff, grid.codec),
        colors,
        packed_lighting: [compressed.r, compressed.g, compressed.b, 0xff],
        path: LightGridAtPointPath::SetFromIndex,
        lighting_sh: grid.codec.pack_sh.map(|pack| pack(&coefficients)),
        vertex_lighting: None,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SmodelLightingCensus {
    pub candidates: usize,
    pub lit: usize,
    pub blocked_unmodelled_row: usize,
    pub blocked_truncated: usize,
    pub blocked_no_live_corner: usize,

    pub corners_sight_suppressed: usize,

    pub corners_needing_sight: usize,
}

impl SmodelLightingCensus {
    fn absorb(&mut self, other: Self) {
        self.lit += other.lit;
        self.blocked_unmodelled_row += other.blocked_unmodelled_row;
        self.blocked_truncated += other.blocked_truncated;
        self.blocked_no_live_corner += other.blocked_no_live_corner;
        self.corners_sight_suppressed += other.corners_sight_suppressed;
        self.corners_needing_sight += other.corners_needing_sight;
    }

    fn record_block(&mut self, reason: BlockedReason) {
        match reason {
            BlockedReason::UnmodelledRowBranch => self.blocked_unmodelled_row += 1,
            BlockedReason::TruncatedZoneData => self.blocked_truncated += 1,
            BlockedReason::NoLiveCorner => self.blocked_no_live_corner += 1,
        }
    }
}

pub fn build_smodel_lighting_samples_with_sight(
    grid: &GridView<'_>,
    origins: &[(usize, [f32; 3])],
    sight_clear: Option<&(dyn Fn([f32; 3], [f32; 3]) -> bool + Sync)>,
) -> (Vec<SmodelLightingSample>, SmodelLightingCensus) {
    let mut census = SmodelLightingCensus {
        candidates: origins.len(),
        ..SmodelLightingCensus::default()
    };
    if origins.is_empty() {
        return (Vec::new(), census);
    }

    use rayon::prelude::*;

    let worker_count = rayon::current_num_threads().max(1);
    let chunk_size = origins.len().div_ceil(worker_count);

    let per_chunk: Vec<_> = origins
        .par_chunks(chunk_size)
        .map(|chunk| {
            let mut tiles = Vec::with_capacity(chunk.len());
            let mut census = SmodelLightingCensus::default();
            for &(authored_slot, lighting_origin) in chunk {
                let sight_clear =
                    sight_clear.map(|clear| clear as &dyn Fn([f32; 3], [f32; 3]) -> bool);
                match sample_light_grid_with_sight(grid, lighting_origin, sight_clear) {
                    Ok(sample) => {
                        census.lit += 1;
                        census.corners_needing_sight += usize::from(sample.corners_needing_sight);
                        census.corners_sight_suppressed +=
                            usize::from(sample.corners_sight_suppressed);
                        tiles.push(SmodelLightingSample {
                            authored_slot,
                            lighting_origin,
                            tile_rgba: sample.tile,
                            colors: sample.colors,
                            packed_lighting: [
                                sample.compressed[0],
                                sample.compressed[1],
                                sample.compressed[2],
                                0xff,
                            ],
                            path: sample.path,
                            lighting_sh: sample.lighting_sh,
                            vertex_lighting: None,
                        });
                    }
                    Err(reason) => census.record_block(reason),
                }
            }
            (tiles, census)
        })
        .collect();
    let mut tiles = Vec::new();
    for (chunk_tiles, chunk_census) in per_chunk {
        tiles.extend(chunk_tiles);
        census.absorb(chunk_census);
    }
    (tiles, census)
}

pub fn collect_smodel_lighting_origins(
    stream: &ZoneStream<'_>,
    world: GfxWorldGeometry,
) -> Vec<(usize, [f32; 3])> {
    let Some(smodel_insts) = world.smodel_insts else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(world.smodel_count);
    for i in 0..world.smodel_count {
        let inst = smodel_insts.at(i * GFX_STATIC_MODEL_INST_SIZE);
        let Ok(bytes) = stream.slice_at(inst, 0, GFX_STATIC_MODEL_INST_SIZE) else {
            continue;
        };
        let Some(origin) = lighting_origin_from_inst_bytes(bytes) else {
            continue;
        };
        out.push((i, origin));
    }
    out
}


mod cooked_codec {
    pub fn serialize<S: serde::Serializer>(codec: &&super::LightGridCodec, s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(codec.id, s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<&'static super::LightGridCodec, D::Error> {
        let id = <String as serde::Deserialize>::deserialize(d)?;
        if id == super::RGB8_LIGHT_GRID_CODEC.id { return Ok(&super::RGB8_LIGHT_GRID_CODEC); }
        crate::model_families().iter().map(|(_, family)| family.light_grid).find(|codec| codec.id == id)
            .ok_or_else(|| serde::de::Error::custom("unknown light-grid codec"))
    }
}
mod lighting_bytes {
    pub fn serialize<S: serde::Serializer, const N: usize>(value: &[u8; N], s: S) -> Result<S::Ok, S::Error> {
        serde::Serialize::serialize(value.as_slice(), s)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>, const N: usize>(d: D) -> Result<[u8; N], D::Error> {
        <Vec<u8> as serde::Deserialize>::deserialize(d)?.try_into().map_err(|_| serde::de::Error::custom("invalid model lighting row"))
    }
}
