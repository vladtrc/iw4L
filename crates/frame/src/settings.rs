pub use runtime_contracts::settings::{DisplayResolution, GameSettings as GameSettingsValue};
pub type GameSettings = crate::FrameValue<GameSettingsValue>;

impl GameSettings {
    pub const FOV_DEFAULT: f32 = GameSettingsValue::FOV_DEFAULT;
    pub const FOV_MIN: f32 = GameSettingsValue::FOV_MIN;
    pub const FOV_MAX: f32 = GameSettingsValue::FOV_MAX;
    pub const PAD_SENSITIVITY_PRESETS: [f32; 10] = GameSettingsValue::PAD_SENSITIVITY_PRESETS;
    pub const PAD_LAYOUT_CUSTOM: u8 = GameSettingsValue::PAD_LAYOUT_CUSTOM;
}
