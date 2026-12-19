use dpvs_iw4::{GfxDrawSurf, add_bsp_draw_surfs_range_sun_shadow_fast};

pub fn add_bsp_sun_shadow_partition(
    begin: u32,
    end: u32,
    surface_vis: &[u8],
    caster_words: &[u32],
    surface_materials: &[GfxDrawSurf],
    out: &mut [u16],
) -> usize {
    add_bsp_draw_surfs_range_sun_shadow_fast(
        begin,
        end,
        surface_vis,
        caster_words,
        surface_materials,
        out,
    )
}
