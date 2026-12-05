use glam::{DVec2, UVec2, Vec2};
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PresentMode {
    AutoVsync,
    AutoNoVsync,
    #[default]
    Fifo,
    FifoRelaxed,
    Mailbox,
    Immediate,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CompositeAlphaMode {
    #[default]
    Auto,
    Opaque,
    PreMultiplied,
    PostMultiplied,
    Inherit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WindowMode {
    #[default]
    Windowed,
    BorderlessFullscreen,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowResolution {
    physical: UVec2,
    scale: f32,
}

impl Default for WindowResolution {
    fn default() -> Self {
        (1280, 720).into()
    }
}

impl From<(u32, u32)> for WindowResolution {
    fn from((width, height): (u32, u32)) -> Self {
        Self {
            physical: UVec2::new(width, height),
            scale: 1.0,
        }
    }
}

impl WindowResolution {
    pub fn physical_width(self) -> u32 {
        self.physical.x
    }
    pub fn physical_height(self) -> u32 {
        self.physical.y
    }
    pub fn scale_factor(self) -> f32 {
        self.scale
    }
    pub fn set_scale_factor(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0.0 {
            self.scale = scale;
        }
    }
    pub fn set_physical_resolution(&mut self, width: u32, height: u32) {
        self.physical = UVec2::new(width, height);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub title: String,
    pub resolution: WindowResolution,
    pub mode: WindowMode,
    pub present_mode: PresentMode,
    pub composite_alpha_mode: CompositeAlphaMode,
    pub desired_maximum_frame_latency: Option<NonZeroU32>,
    pub focused: bool,
    pub visible: bool,
    pub resizable: bool,
    pub decorations: bool,
    pub transparent: bool,
    pub cursor_physical: Option<DVec2>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            title: "IW4L".into(),
            resolution: WindowResolution::default(),
            mode: WindowMode::default(),
            present_mode: PresentMode::default(),
            composite_alpha_mode: CompositeAlphaMode::default(),
            desired_maximum_frame_latency: None,
            focused: true,
            visible: true,
            resizable: true,
            decorations: true,
            transparent: false,
            cursor_physical: None,
        }
    }
}

impl Window {
    pub fn width(&self) -> f32 {
        self.physical_width() as f32 / self.resolution.scale_factor()
    }
    pub fn height(&self) -> f32 {
        self.physical_height() as f32 / self.resolution.scale_factor()
    }
    pub fn physical_width(&self) -> u32 {
        self.resolution.physical_width()
    }
    pub fn physical_height(&self) -> u32 {
        self.resolution.physical_height()
    }
    pub fn physical_size(&self) -> UVec2 {
        self.resolution.physical
    }
    pub fn cursor_position(&self) -> Option<Vec2> {
        let p = self.cursor_physical?;
        (p.is_finite()
            && p.x >= 0.0
            && p.y >= 0.0
            && p.x < self.physical_width() as f64
            && p.y < self.physical_height() as f64)
            .then(|| (p / self.resolution.scale_factor() as f64).as_vec2())
    }
    pub fn set_physical_cursor_position(&mut self, position: Option<DVec2>) {
        self.cursor_physical = position;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorGrabMode {
    #[default]
    None,
    Locked,
    Confined,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorOptions {
    pub grab_mode: CursorGrabMode,
    pub visible: bool,
}

impl Default for CursorOptions {
    fn default() -> Self {
        Self {
            grab_mode: CursorGrabMode::None,
            visible: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NativeWindowId(pub u64);

impl NativeWindowId {
    pub const PRIMARY: Self = Self(1);
}

#[derive(Clone, Debug, PartialEq)]
pub struct WindowRuntime {
    pub id: NativeWindowId,
    pub window: Window,
    pub cursor: CursorOptions,
}

impl WindowRuntime {
    pub fn apply_controls(&mut self, requested: &Self) {
        let next = &requested.window;
        self.window.title.clone_from(&next.title);
        self.window.mode = next.mode;
        self.window
            .resolution
            .set_physical_resolution(next.physical_width(), next.physical_height());
        self.window.present_mode = next.present_mode;
        self.window.composite_alpha_mode = next.composite_alpha_mode;
        self.window.desired_maximum_frame_latency = next.desired_maximum_frame_latency;
        self.window.visible = next.visible;
        self.window.resizable = next.resizable;
        self.window.decorations = next.decorations;
        self.window.transparent = next.transparent;
        self.cursor = requested.cursor;
    }

    pub fn primary(window: Window) -> Self {
        Self {
            id: NativeWindowId::PRIMARY,
            window,
            cursor: CursorOptions::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_size_and_cursor_follow_display_scale() {
        let mut window = Window {
            resolution: (1600, 900).into(),
            ..Default::default()
        };
        window.resolution.set_scale_factor(2.0);
        assert_eq!(window.physical_size(), UVec2::new(1600, 900));
        assert_eq!((window.width(), window.height()), (800.0, 450.0));
        window.set_physical_cursor_position(Some(DVec2::new(400.0, 200.0)));
        assert_eq!(window.cursor_position(), Some(Vec2::new(200.0, 100.0)));
        window.resolution.set_physical_resolution(320, 240);
        assert_eq!(window.cursor_position(), None);
        window.resolution.set_scale_factor(f32::NAN);
        assert_eq!(window.resolution.scale_factor(), 2.0);
        window.set_physical_cursor_position(None);
        assert_eq!(window.cursor_position(), None);
    }
}
