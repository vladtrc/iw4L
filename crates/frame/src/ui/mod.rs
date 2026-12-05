use bevy_app::prelude::*;

pub mod audio;
pub mod input;
pub mod menu;

pub use audio::{UiPlayMusic, UiPlayMusicValue, UiPlaySound, UiPlaySoundValue, UiStopMusic};
pub use input::{UiBindRequest, UiBindRequestValue, UiBindingCapture};
pub use menu::{
    AssetFamilies, FrontendContentLoading, HostMatchRules, UiExecCommand, UiMenuDvars, UiMenuKey,
    UiMenuRequest, UiMenuRequestValue, UiExecCommandValue, AssetFamiliesValue, UiPartyState,
};

pub fn register_ui_contracts(app: &mut App) {
    app.init_resource::<UiMenuDvars>()
        .init_resource::<UiBindingCapture>()
        .init_resource::<UiPartyState>()
        .add_message::<UiBindRequest>()
        .add_message::<UiPlaySound>()
        .add_message::<UiPlayMusic>()
        .add_message::<UiStopMusic>()
        .add_message::<UiExecCommand>()
        .add_message::<UiMenuRequest>();
}
