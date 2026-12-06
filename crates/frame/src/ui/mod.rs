pub type UiQueue<T> = crate::FrameValue<runtime_contracts::ui::UiCommandQueue<T>>;

pub mod audio;
pub mod input;
pub mod menu;

pub use audio::{UiPlayMusic, UiPlayMusicValue, UiPlaySound, UiPlaySoundValue, UiStopMusic};
pub use input::{UiBindRequest, UiBindRequestValue, UiBindingCapture};
pub use menu::{
    AssetFamilies, AssetFamiliesValue, FrontendContentLoading, HostMatchRules, UiExecCommand,
    UiExecCommandValue, UiMenuDvars, UiMenuKey, UiMenuRequest, UiMenuRequestValue, UiPartyState,
};
