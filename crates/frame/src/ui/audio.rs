pub use runtime_contracts::ui::{UiPlayMusic as UiPlayMusicValue, UiPlaySound as UiPlaySoundValue};
pub type UiPlayMusic = crate::FrameMessage<UiPlayMusicValue>;
pub type UiPlaySound = crate::FrameMessage<UiPlaySoundValue>;
pub type UiStopMusic = crate::FrameMessage<runtime_contracts::ui::UiStopMusic>;
#[allow(non_upper_case_globals)]
pub const UiStopMusic: UiStopMusic = crate::FrameMessage {
    value: runtime_contracts::ui::UiStopMusic,
};
