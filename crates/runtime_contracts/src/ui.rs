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

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Debug, Clone, PartialEq, Eq)]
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
