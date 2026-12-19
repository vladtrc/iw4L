use asset_model::model_lighting::*;
use lighting_iw4::LIGHT_GRID_COLORS_BYTE_COUNT;
pub fn capture_light_grid(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    grid: ext_t5_fastfile::GfxLightGridGeometry,
) -> Option<OwnedLightGrid> {
    asset_world::native_world::capture_light_grid(grid, &CODEC, |p, off, len| {
        stream.slice_at(p, off, len).ok()
    })
}
pub fn collect_t5_smodel_lighting_origins(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    world: ext_t5_fastfile::GfxWorldGeometry,
) -> Vec<(usize, [f32; 3])> {
    asset_world::native_world::collect_smodel_lighting_origins(
        world.smodel_insts,
        world.smodel_count,
        ext_t5_fastfile::size::GFX_STATIC_MODEL_INST,
        |p, off, len| stream.slice_at(p, off, len).ok(),
    )
}
pub const CODEC: LightGridCodec = LightGridCodec {
    id: "t5-y12u6w6",
    row_bytes: LIGHT_GRID_COLORS_BYTE_COUNT,
    linear_blend: true,
    baked_visibility: false,
    transparent_interior: false,
    supports_palette: false,
    texel_decode_scale: 1.0,
    reflection_probe_alpha_weight: 0.0,
    decode: |bytes| {
        Some(DecodedGridColors {
            directional: ext_t5_fastfile::light_grid::decode_light_grid_colors(bytes)?,
            coefficients: None,
        })
    },
    quantize: |value| {
        ((value * f32::from_bits(0x3d008081)).min(1.0).sqrt() * 255.0).round_ties_even() as u8
    },
    pack_sh: None,
};
