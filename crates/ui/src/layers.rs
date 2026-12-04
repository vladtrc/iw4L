use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UiLayer {
    Hud,

    Debug,

    Shell,

    Loading,

    Overlay,
}

impl UiLayer {
    const COUNT: usize = 5;

    const fn index(self) -> usize {
        match self {
            Self::Hud => 0,
            Self::Debug => 1,
            Self::Shell => 2,
            Self::Loading => 3,
            Self::Overlay => 4,
        }
    }
}

pub use frame::UiDraw;

#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct UiLayers {
    visible: [bool; UiLayer::COUNT],
}

impl Default for UiLayers {
    fn default() -> Self {
        Self {
            visible: [false; UiLayer::COUNT],
        }
    }
}

impl UiLayers {
    pub fn show_only(&mut self, layers: impl IntoIterator<Item = UiLayer>) {
        let mut visible = [false; UiLayer::COUNT];
        for layer in layers {
            visible[layer.index()] = true;
        }
        if self.visible != visible {
            self.visible = visible;
        }
    }

    pub fn is_visible(&self, layer: UiLayer) -> bool {
        self.visible[layer.index()]
    }
}

pub(crate) struct UiLayersPlugin;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApplyUiLayers;

#[derive(Resource, Debug, Default, Clone)]
pub struct UiLayerCpu {
    pub ms: Option<f32>,
    started: Option<Instant>,
}

fn begin_ui_layers(mut cpu: ResMut<UiLayerCpu>) {
    cpu.started = Some(Instant::now());
}

fn end_ui_layers(mut cpu: ResMut<UiLayerCpu>) {
    let Some(started) = cpu.started else {
        return;
    };
    cpu.ms = Some(started.elapsed().as_secs_f32() * 1000.0);
}

impl Plugin for UiLayersPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiLayers>()
            .init_resource::<UiDraw>()
            .init_resource::<UiLayerCpu>()
            .add_systems(
                PostUpdate,
                begin_ui_layers.before(crate::screen::sync_ui_layers),
            )
            .add_systems(PostUpdate, end_ui_layers.in_set(ApplyUiLayers));
    }
}

pub use frame::UiCamera;
