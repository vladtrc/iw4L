use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::ClientSet;
use frame::window::WindowRuntime;

use assets::LoadingScreen;

use crate::native_ui::{NativeUi, canvas::Canvas};
use frame::AppScreen;
use std::sync::Arc;

#[derive(Resource, Clone, Debug)]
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

fn update_gap_ui(
    hud: Res<GapHud>,
    loading: Option<Res<frame::FrameValue<LoadingScreen>>>,
    screen: Res<AppScreen>,
    windows: Option<Res<WindowRuntime>>,
    mut ui: ResMut<NativeUi>,
) {
    let show = loading.is_none() && *screen == AppScreen::Loading;
    let Some(window) = windows.as_deref().map(|runtime| &runtime.window) else {
        ui.set(crate::native_ui::UiCanvasSlot::Gap, None);
        return;
    };
    if !show {
        ui.set(crate::native_ui::UiCanvasSlot::Gap, None);
        return;
    }
    let (width, height) = (window.width(), window.height());
    if !hud.is_changed()
        && ui
            .get(crate::native_ui::UiCanvasSlot::Gap)
            .as_ref()
            .is_some_and(|canvas| canvas.width == width && canvas.height == height)
    {
        return;
    }
    let mut canvas = Canvas::new(width, height);
    canvas.rect([0., 0., width, height], [0.05, 0.06, 0.08, 1.0]);
    canvas.text([24., 24.], 28., [0.9, 0.9, 0.85, 1.], hud.title.clone());
    canvas.text([24., 60.], 16., [0.75, 0.78, 0.7, 1.], hud.body.join("\n"));
    ui.set(crate::native_ui::UiCanvasSlot::Gap, Some(Arc::new(canvas)));
}

pub(crate) fn register_gap_hud_systems(app: &mut App) {
    app.init_resource::<GapHud>()
        .add_systems(Update, update_gap_ui.in_set(ClientSet::Ui));
}
