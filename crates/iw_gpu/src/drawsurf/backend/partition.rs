use crate::drawsurf::backend::{ShadowDrawListWork, draw_surf_list_work_shadow};
use render_frame::{ShadowGeometryStreams, SunShadowAtlasProfile, SunShadowViewport};

pub const SUN_SHADOW_FORCED_PROFILE: SunShadowAtlasProfile = SunShadowAtlasProfile::Large;

pub const SHADOWMAP_CLEAR_Z: f32 = 1.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct D3dScissorRect {
    pub left: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
}

pub fn set_viewport_and_scissor(viewport: SunShadowViewport) -> D3dScissorRect {
    D3dScissorRect {
        left: viewport.x,
        top: viewport.y,
        right: viewport.x.saturating_add(viewport.width),
        bottom: viewport.y.saturating_add(viewport.height),
    }
}

#[derive(Clone, Debug)]
pub struct SunShadowPartitionPass {
    pub cleared: bool,
    pub scissor: D3dScissorRect,
    pub viewport: SunShadowViewport,
    pub work: Option<ShadowDrawListWork>,
}

pub fn draw_sun_shadow_map_partition(
    partition: u32,
    profile: SunShadowAtlasProfile,
    packed: Option<&ShadowGeometryStreams>,
) -> Option<SunShadowPartitionPass> {
    let viewport = profile.partition_viewport(partition)?;
    let scissor = set_viewport_and_scissor(viewport);
    Some(SunShadowPartitionPass {
        cleared: partition == 0,
        scissor,
        viewport,
        work: packed.map(|lists| draw_surf_list_work_shadow(lists, true)),
    })
}

pub fn draw_sun_shadow_map_forced(
    partition: u32,
    packed: Option<&ShadowGeometryStreams>,
) -> Option<SunShadowPartitionPass> {
    draw_sun_shadow_map_partition(partition, SUN_SHADOW_FORCED_PROFILE, packed)
}
