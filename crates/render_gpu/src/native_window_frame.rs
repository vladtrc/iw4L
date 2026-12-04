use bevy::{
    prelude::*,
    window::{CompositeAlphaMode, PresentMode, PrimaryWindow},
};
use frame::render_runtime::Extract;
use gpu_core::{surface::SurfaceSettings, wgpu};

pub struct WindowFrame {
    pub entity: Entity,
    pub settings: SurfaceSettings,
    pub initial_present: bool,
}

#[derive(Default, Resource)]
pub struct NativeWindowFrame(pub Option<WindowFrame>);

/// The native surface consumes a plain window snapshot, not a render-world
/// window entity or a framework-owned swap chain.
pub fn extract_native_window(
    windows: Extract<Query<(Entity, &Window), With<PrimaryWindow>>>,
    mut frame: ResMut<NativeWindowFrame>,
) {
    let Some((entity, window)) = windows.iter().next() else {
        frame.0 = None;
        return;
    };
    let initial_present = frame
        .0
        .as_ref()
        .filter(|previous| previous.entity == entity)
        .is_none_or(|previous| previous.initial_present);
    frame.0 = Some(WindowFrame {
        entity,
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
