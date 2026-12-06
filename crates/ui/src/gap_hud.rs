use std::sync::Arc;

use frame::{AppScreen, FrameState};

use crate::UiState;
use crate::native_ui::canvas::Canvas;

#[derive(Clone, Debug)]
pub struct GapHud {
    pub title: String,
    pub body: Vec<String>,
}

impl Default for GapHud {
    fn default() -> Self {
        Self {
            title: "iw4l".into(),
            body: vec!["waiting for launch status…".into()],
        }
    }
}

pub(crate) fn update_gap_ui(
    frame: &FrameState,
    session: &session::SessionState,
    ui: &mut UiState,
) {
    let show = session.loading_screen.is_none() && frame.screen == AppScreen::Loading;
    let Some(window) = frame.window.as_ref().map(|runtime| &runtime.window) else {
        ui.native_ui.set(crate::native_ui::UiCanvasSlot::Gap, None);
        return;
    };
    if !show {
        ui.native_ui.set(crate::native_ui::UiCanvasSlot::Gap, None);
        return;
    }
    let (width, height) = (window.width(), window.height());
    let hud_rev = ui.gap_hud.rev();
    if hud_rev == ui.last_gap_hud_rev
        && ui
            .native_ui
            .get(crate::native_ui::UiCanvasSlot::Gap)
            .as_ref()
            .is_some_and(|canvas| canvas.width == width && canvas.height == height)
    {
        return;
    }
    ui.last_gap_hud_rev = hud_rev;
    let hud = ui.gap_hud.get();
    let mut canvas = Canvas::new(width, height);
    canvas.rect([0., 0., width, height], [0.05, 0.06, 0.08, 1.0]);
    canvas.text([24., 24.], 28., [0.9, 0.9, 0.85, 1.], hud.title.clone());
    canvas.text([24., 60.], 16., [0.75, 0.78, 0.7, 1.], hud.body.join("\n"));
    ui.native_ui
        .set(crate::native_ui::UiCanvasSlot::Gap, Some(Arc::new(canvas)));
}
