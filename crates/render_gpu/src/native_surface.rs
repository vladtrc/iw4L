use crate::native_view::NativeFrameState;
use bevy_ecs::prelude::*;
use gpu_core::wgpu;
pub use render_contracts::surface::NativeSurfaceSource;
use render_scene::{NativeDevice, NativeQueue};

pub fn extract_surface_source(main: &World) -> Option<NativeSurfaceSource> {
    let source = main.get_resource::<NativeSurfaceSource>()?;
    if let Err(error) = source.refresh() {
        diag::error!(World, "native surface recreation: {error}");
    }
    Some(source.clone())
}

/// Number of acquired frames actually passed to the native queue for presentation.
#[derive(Default, Resource)]
pub struct NativePresentedFrames(pub u64);

pub(crate) fn render_native_frame(
    world: &mut World,
    owner: &mut NativeFrameState,
    passes: &mut frame::NativeViewPasses,
) {
    crate::native_view::render_native_graph(world, owner, passes);
    if owner
        .surface
        .present(&mut owner.window, world.resource::<NativeQueue>())
    {
        world.resource_mut::<NativePresentedFrames>().0 += 1;
    }
    let _ = world
        .resource::<NativeDevice>()
        .wgpu_device()
        .poll(wgpu::PollType::Poll);
}
