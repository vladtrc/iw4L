use crate::native_adapter::NativeTimingResults;
use crate::native_adapter::RenderValue;
use bevy_ecs::prelude::*;
use frame::window::WindowRuntime;

pub type RenderFrameDiag = RenderValue<render_gpu::diag::render_frame_diag::RenderFrameDiag>;
type SharedRenderStagesSlot =
    RenderValue<render_gpu::diag::render_frame_diag::SharedRenderStagesSlot>;

pub(crate) fn register_render_frame_diag(world: &mut World) {
    let slot = render_gpu::diag::render_frame_diag::SharedRenderStagesSlot::default();
    world.insert_resource(SharedRenderStagesSlot::new(slot.clone()));
    world.init_resource::<RenderFrameDiag>();
    crate::native_adapter::set_render_stages(world, slot);
}

#[derive(Default)]
pub struct RenderDiagRuntime {
    slot: Option<render_gpu::diag::render_frame_diag::SharedRenderStagesSlot>,
    last_gpu_batch: Option<u64>,
}

impl RenderDiagRuntime {
    pub fn take(world: &mut World) -> Self {
        Self {
            slot: world
                .remove_resource::<SharedRenderStagesSlot>()
                .map(|slot| slot.value().clone()),
            last_gpu_batch: None,
        }
    }

    pub fn update(&mut self, world: &mut World) {
        let Some(slot) = &self.slot else {
            return;
        };
        world.resource_scope(|world, mut diag: Mut<RenderFrameDiag>| {
            render_gpu::diag::render_frame_diag::sample_render_frame_diag(
                slot,
                &mut diag,
                world
                    .get_resource::<NativeTimingResults>()
                    .map(|timings| timings.value()),
                world
                    .get_resource::<WindowRuntime>()
                    .map(|runtime| &runtime.value),
                &mut self.last_gpu_batch,
            );
        });
    }
}
