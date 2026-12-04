#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug)]
pub struct UiPlaySound {
    pub alias: String,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug)]
pub struct UiPlayMusic {
    pub alias: String,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug, Default)]
pub struct UiStopMusic;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default)]
pub struct UiBindingCapture {
    pub command: Option<String>,
    pub consumed_input: bool,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug)]
pub struct UiBindRequest {
    pub command: String,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug)]
pub struct UiPartyState {
    pub active: bool,
    pub in_lobby: bool,
    pub is_host: bool,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug)]
pub struct FrontendContentLoading;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Default, Debug)]
pub struct HostMatchRules(pub Vec<(String, String)>);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug)]
pub struct UiExecCommand {
    pub text: String,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UiMenuRequest {
    Toggle,
    RestoreLobby,
    Open(String),
    Close(String),
    Focus { menu: String, item: String },
    Key(UiMenuKey),
    Text(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiMenuKey {
    Escape,
    Enter,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    Backspace,
    Delete,
}
