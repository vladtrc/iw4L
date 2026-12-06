use crate::drawsurf::backend::partition::{D3dScissorRect, set_viewport_and_scissor};
use crate::drawsurf::backend::{ShadowDrawListWork, draw_surf_list_work_shadow};
use lighting_iw4::SpotShadowSlotPlan;
use render_frame::{ShadowGeometryStreams, SunShadowViewport};

#[derive(Clone, Debug)]
pub struct SpotShadowMapPass {
    pub render_target_id: u8,
    pub scissor: D3dScissorRect,
    pub viewport: SunShadowViewport,
    pub work: Option<ShadowDrawListWork>,
}

fn plan_viewport(plan: SpotShadowSlotPlan) -> SunShadowViewport {
    SunShadowViewport {
        x: plan.viewport_x,
        y: plan.viewport_y,
        width: plan.viewport_size,
        height: plan.viewport_size,
    }
}

pub fn draw_spot_shadow_map(
    _slot_index: u32,
    plan: SpotShadowSlotPlan,
    packed: Option<&ShadowGeometryStreams>,
) -> SpotShadowMapPass {
    let viewport = plan_viewport(plan);
    let scissor = set_viewport_and_scissor(viewport);
    SpotShadowMapPass {
        render_target_id: plan.render_target_id,
        scissor,
        viewport,
        work: packed.map(|lists| draw_surf_list_work_shadow(lists, false)),
    }
}
