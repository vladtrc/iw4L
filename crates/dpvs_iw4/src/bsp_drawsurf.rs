use crate::GfxDrawSurf;

pub trait BspSurfaceDrawFields: Copy {
    fn first_vertex(self) -> u32;
    fn tri_count(self) -> u16;
    fn base_index(self) -> u32;
    fn lightmap_index(self) -> u8;
    fn reflection_probe_index(self) -> u8;
    fn primary_light_index(self) -> u8;
}

const BSP_KEY_LOW_MASK: u32 = 0xc0ff_0000;
const BSP_KEY_HIGH_MASK: u32 = 0x001f_e3ff;

#[must_use]
pub const fn bsp_draw_surf_setup_key(draw_surf: GfxDrawSurf) -> (u32, u32) {
    (
        draw_surf.packed as u32 & BSP_KEY_LOW_MASK,
        (draw_surf.packed >> 32) as u32 & BSP_KEY_HIGH_MASK,
    )
}

#[must_use]
pub fn bsp_draw_surf_run_continues<S: BspSurfaceDrawFields>(
    previous: S,
    previous_draw_surf: GfxDrawSurf,
    current: S,
    current_draw_surf: GfxDrawSurf,
) -> bool {
    let previous_key = bsp_draw_surf_setup_key(previous_draw_surf);
    let current_key = bsp_draw_surf_setup_key(current_draw_surf);
    current.base_index() == previous.base_index() + previous.tri_count() as u32 * 3
        && current.first_vertex() == previous.first_vertex()
        && current.lightmap_index() == previous.lightmap_index()
        && current.reflection_probe_index() == previous.reflection_probe_index()
        && current.primary_light_index() == previous.primary_light_index()
        && current_key.0 == previous_key.0
        && current_key.1 == previous_key.1
}
