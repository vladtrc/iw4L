pub use render_anim::occupancy::dyn_ent::{
    DynEntBrushPrimaryLightVis, DynEntCellBits, DynEntPrimaryLightVis, ensure_primary_light_words,
    fpv_frustum_planes, relink_dyn_ent_primary_lights, sphere_behind_frustum, xmodel_phys_hull,
    xmodel_radius,
};
pub use render_anim::{DynEntPhysClip, DynEntPhysWorld};

use render_frontend::{WORKER_CMD_CELL_DYN_MODEL, WorkerCmdBusyInput};

pub(crate) fn run_drain_cell_dyn_model_cmds(frontend: &mut crate::RenderFrontendState) {
    let _ = frontend.frontend_worker_cmds.queues.wait_of_type(
        WORKER_CMD_CELL_DYN_MODEL,
        WorkerCmdBusyInput::default(),
        |_| {},
    );
}
