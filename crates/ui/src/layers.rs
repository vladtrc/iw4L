use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

pub use frame::{UiLayer, UiLayers};
pub use frame::UiDraw;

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
