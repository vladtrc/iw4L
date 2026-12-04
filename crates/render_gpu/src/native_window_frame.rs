use bevy_ecs::prelude::*;
use frame::window::{CompositeAlphaMode, NativeWindowId, PresentMode, WindowRuntime};
use gpu_core::{surface::SurfaceSettings, wgpu};

pub struct WindowFrame {
    pub id: NativeWindowId,
    pub settings: SurfaceSettings,
    pub initial_present: bool,
}

#[derive(Default, Resource)]
pub struct NativeWindowFrame(pub Option<WindowFrame>);

/// The native surface consumes a plain window snapshot, not a render-world
/// window entity or a framework-owned swap chain.
pub fn extract_native_window(main: &World, render: &mut World) {
    let mut frame = render.resource_mut::<NativeWindowFrame>();
    let Some(runtime) = main.get_resource::<WindowRuntime>() else {
        frame.0 = None;
        return;
    };
    let window = &runtime.window;
    let id = runtime.id;
    let initial_present = frame
        .0
        .as_ref()
        .filter(|previous| previous.id == id)
        .is_none_or(|previous| previous.initial_present);
    frame.0 = Some(WindowFrame {
        id,
        initial_present,
        settings: SurfaceSettings {
            width: window.physical_width(),
            height: window.physical_height(),
            present_mode: match window.present_mode {
                PresentMode::AutoVsync => wgpu::PresentMode::AutoVsync,
                PresentMode::AutoNoVsync => wgpu::PresentMode::AutoNoVsync,
                PresentMode::Fifo => wgpu::PresentMode::Fifo,
                PresentMode::FifoRelaxed => wgpu::PresentMode::FifoRelaxed,
                PresentMode::Mailbox => wgpu::PresentMode::Mailbox,
                PresentMode::Immediate => wgpu::PresentMode::Immediate,
            },
            alpha_mode: match window.composite_alpha_mode {
                CompositeAlphaMode::Auto => wgpu::CompositeAlphaMode::Auto,
                CompositeAlphaMode::Opaque => wgpu::CompositeAlphaMode::Opaque,
                CompositeAlphaMode::PreMultiplied => wgpu::CompositeAlphaMode::PreMultiplied,
                CompositeAlphaMode::PostMultiplied => wgpu::CompositeAlphaMode::PostMultiplied,
                CompositeAlphaMode::Inherit => wgpu::CompositeAlphaMode::Inherit,
            },
            frame_latency: window
                .desired_maximum_frame_latency
                .map_or(2, |value| value.get()),
        },
    });
}
