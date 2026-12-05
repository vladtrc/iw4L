use bevy_ecs::prelude::SystemSet;
pub use runtime_contracts::screen_effects::ScreenEffectsView as ScreenEffectsViewValue;
pub type ScreenEffectsView = crate::FrameValue<ScreenEffectsViewValue>;
pub type ScreenEffectsDvars = crate::FrameValue<runtime_contracts::screen_effects::ScreenEffectsDvars>;
pub type ScreenBlurRequest = crate::FrameValue<runtime_contracts::screen_effects::ScreenBlurRequest>;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScreenEffectsPublished;
