use asset_model::model_lighting::*;
pub fn capture_light_grid(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    grid: ext_iw5_fastfile::GfxLightGridGeometry,
) -> Option<OwnedLightGrid> {
    asset_world::native_world::capture_light_grid(grid, &RGB8_LIGHT_GRID_CODEC, |p, off, len| {
        stream.slice_at(p, off, len).ok()
    })
}
pub fn collect_iw5_smodel_lighting_origins(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    world: ext_iw5_fastfile::GfxWorldGeometry,
) -> Vec<(usize, [f32; 3])> {
    asset_world::native_world::collect_smodel_lighting_origins(
        world.smodel_insts,
        world.smodel_count,
        ext_iw5_fastfile::size::GFX_STATIC_MODEL_INST,
        |p, off, len| stream.slice_at(p, off, len).ok(),
    )
}
