use std::collections::BTreeMap;

use frame::FrameState;
use frame::window::PresentMode;

use crate::UiState;

#[derive(Clone, Debug, Default)]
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

pub struct PresentModeOverride(pub PresentMode);

#[derive(Default)]
pub struct WindowControlRuntime {
    applied: Option<(frame::DisplayResolution, bool, PresentMode)>,
}

impl WindowControlRuntime {
    pub fn apply(&mut self, frame: &mut FrameState, ui: &UiState) {
        let settings = frame.settings.get();
        let (resolution, fullscreen, vsync) =
            (settings.resolution, settings.fullscreen, settings.vsync);
        let present_mode = ui.present_mode_override.as_ref().map_or_else(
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
        let Some(runtime) = frame.window.as_mut() else {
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
