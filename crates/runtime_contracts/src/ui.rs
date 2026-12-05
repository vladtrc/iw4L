pub struct UiCommandQueue<T> {
    current: Vec<T>,
    previous: Vec<T>,
}

impl<T> Default for UiCommandQueue<T> {
    fn default() -> Self {
        Self { current: Vec::new(), previous: Vec::new() }
    }
}

impl<T> UiCommandQueue<T> {
    pub fn write(&mut self, command: T) {
        self.current.push(command);
    }

    pub fn read(&mut self) -> impl Iterator<Item = T> + '_ {
        self.previous.drain(..).chain(self.current.drain(..))
    }

    pub fn clear(&mut self) {
        self.previous.clear();
        self.current.clear();
    }

    pub fn advance_frame(&mut self) {
        self.previous.clear();
        std::mem::swap(&mut self.previous, &mut self.current);
    }
}

#[derive(Clone, Debug)]
pub struct UiPlaySound {
    pub alias: String,
}

#[derive(Clone, Debug)]
pub struct UiPlayMusic {
    pub alias: String,
}

#[derive(Clone, Debug, Default)]
pub struct UiStopMusic;

#[derive(Default)]
pub struct UiBindingCapture {
    pub command: Option<String>,
    pub consumed_input: bool,
}

#[derive(Clone, Debug)]
pub struct UiBindRequest {
    pub command: String,
}

#[derive(Default, Debug)]
pub struct UiPartyState {
    pub active: bool,
    pub in_lobby: bool,
    pub is_host: bool,
}

#[derive(Default, Debug)]
pub struct FrontendContentLoading;

#[derive(Clone, Default, Debug)]
pub struct HostMatchRules(pub Vec<(String, String)>);

#[derive(Clone, Debug)]
pub struct UiExecCommand {
    pub text: String,
}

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
