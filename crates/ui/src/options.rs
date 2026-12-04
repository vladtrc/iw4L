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

pub(crate) fn apply_window_settings(
    settings: Res<frame::GameSettings>,
    present_override: Option<Res<PresentModeOverride>>,
    mut windows: Option<ResMut<WindowRuntime>>,
    mut applied: Local<Option<(frame::DisplayResolution, bool, PresentMode)>>,
) {
    let present_mode = present_override.map_or_else(
        || {
            if settings.vsync {
                PresentMode::AutoVsync
            } else {
                PresentMode::AutoNoVsync
            }
        },
        |mode| mode.0,
    );
    let display = (settings.resolution, settings.fullscreen, present_mode);
    if applied.as_ref() == Some(&display) {
        return;
    }
    let Some(window) = windows.as_deref_mut().map(|runtime| &mut runtime.window) else {
        return;
    };
    // Fullscreen covers the display; there the resolution sets the render size.
    if !settings.fullscreen {
        window
            .resolution
            .set_physical_resolution(settings.resolution.width, settings.resolution.height);
    }
    window.mode = if settings.fullscreen {
        frame::window::WindowMode::BorderlessFullscreen
    } else {
        frame::window::WindowMode::Windowed
    };
    window.present_mode = present_mode;
    *applied = Some(display);
}
