use bevy_ecs::prelude::SystemSet;
pub use runtime_contracts::screen_effects::*;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScreenEffectsPublished;
