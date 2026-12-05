use bevy_ecs::prelude::*;
use frame::window::PresentMode;
use frame::window::WindowRuntime;
use std::collections::BTreeMap;

#[derive(Resource, Clone, Debug, Default)]
pub struct BindingView {
    pub chords: BTreeMap<u32, String>,
    pub listening: Option<u32>,
    pub revision: u64,
}

impl BindingView {
    pub fn chord(&self, command_id: u32) -> &str {
        self.chords
            .get(&command_id)
            .map(String::as_str)
            .unwrap_or("UNBOUND")
    }
}

#[derive(Resource)]
pub struct PresentModeOverride(pub PresentMode);

#[derive(Default)]
pub struct WindowControlRuntime {
    applied: Option<(frame::DisplayResolution, bool, PresentMode)>,
}

impl WindowControlRuntime {
    pub fn apply(&mut self, world: &mut World) {
        let Some(settings) = world.get_resource::<frame::GameSettings>() else {
            return;
        };
        let (resolution, fullscreen, vsync) =
            (settings.resolution, settings.fullscreen, settings.vsync);
        let present_override = world.get_resource::<PresentModeOverride>();
        let present_mode = present_override.map_or_else(
            || {
                if vsync {
                    PresentMode::AutoVsync
                } else {
                    PresentMode::AutoNoVsync
                }
            },
            |mode| mode.0,
        );
        let display = (resolution, fullscreen, present_mode);
        if self.applied.as_ref() == Some(&display) {
            return;
        }
        let Some(mut runtime) = world.get_resource_mut::<WindowRuntime>() else {
            return;
        };
        let window = &mut runtime.window;
        // Fullscreen covers the display; there the resolution sets the render size.
        if !fullscreen {
            window
                .resolution
                .set_physical_resolution(resolution.width, resolution.height);
        }
        window.mode = if fullscreen {
            frame::window::WindowMode::BorderlessFullscreen
        } else {
            frame::window::WindowMode::Windowed
        };
        window.present_mode = present_mode;
        self.applied = Some(display);
    }
}
