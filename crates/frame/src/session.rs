use bevy_ecs::prelude::*;
pub use runtime_contracts::session::*;
pub use runtime_contracts::session::{
    ClassSelectHandoff as ClassSelectHandoffValue, HudInputView as HudInputViewValue,
    InstalledMatch as InstalledMatchValue, LaunchReport as LaunchReportValue,
    LifeEnded as LifeEndedValue, LifeStarted as LifeStartedValue, ViewSubject as ViewSubjectValue,
};
pub use runtime_contracts::{
    LaunchIdentity as LaunchIdentityValue, MapLoadApproved as MapLoadApprovedValue,
    MapLoadFailed as MapLoadFailedValue, RuntimeRole as RuntimeRoleValue,
    WorldProducts as WorldProductsValue,
};
pub use runtime_contracts::{MatchKey, TeardownReason};

pub type RuntimeRole = crate::FrameValue<RuntimeRoleValue>;
#[allow(non_upper_case_globals)]
impl RuntimeRole {
    pub const Listen: Self = Self {
        value: RuntimeRoleValue::Listen,
    };
    pub const Dedicated: Self = Self {
        value: RuntimeRoleValue::Dedicated,
    };
    pub const Client: Self = Self {
        value: RuntimeRoleValue::Client,
    };
    pub const Replay: Self = Self {
        value: RuntimeRoleValue::Replay,
    };
}

pub type LaunchIdentity = crate::FrameValue<LaunchIdentityValue>;
pub type WorldProducts = crate::FrameValue<WorldProductsValue>;
impl WorldProducts {
    pub fn from_walk(id: u64) -> Self {
        Self::wrap(WorldProductsValue::from_walk(id))
    }
}
#[allow(non_snake_case)]
pub fn WorldProducts(id: Option<u64>) -> WorldProducts {
    WorldProducts::wrap(WorldProductsValue(id))
}
pub type MapLoadApproved = crate::FrameMessage<MapLoadApprovedValue>;
pub type MapLoadFailed = crate::FrameMessage<MapLoadFailedValue>;
pub type LaunchReport = crate::FrameValue<LaunchReportValue>;
pub type ClassSelectHandoff = crate::FrameValue<ClassSelectHandoffValue>;
pub type InstalledMatch = crate::FrameValue<InstalledMatchValue>;
pub type HudInputView = crate::FrameValue<HudInputViewValue>;
pub type LifeStarted = crate::FrameMessage<LifeStartedValue>;
pub type LifeEnded = crate::FrameMessage<LifeEndedValue>;

pub type AppScreen = crate::FrameValue<runtime_contracts::session::AppScreen>;
#[allow(non_upper_case_globals)]
impl AppScreen {
    pub const MainMenu: Self = Self {
        value: runtime_contracts::session::AppScreen::MainMenu,
    };
    pub const Loading: Self = Self {
        value: runtime_contracts::session::AppScreen::Loading,
    };
    pub const ClassSelect: Self = Self {
        value: runtime_contracts::session::AppScreen::ClassSelect,
    };
    pub const InGame: Self = Self {
        value: runtime_contracts::session::AppScreen::InGame,
    };
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewSubject(pub ViewSubjectValue);
impl std::ops::Deref for ViewSubject {
    type Target = ViewSubjectValue;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
#[allow(non_upper_case_globals)]
impl ViewSubject {
    pub const None: Self = Self(ViewSubjectValue::None);
}

#[derive(Resource, Clone, Debug, PartialEq, Eq)]
pub struct HostClassLoadouts {
    pub slots: Vec<HostClassSlot>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostClassSlot {
    pub name: String,
    pub primary: String,
    pub primary_attachments: Vec<String>,
    pub secondary: String,
    pub secondary_attachments: Vec<String>,
    pub lethal: String,
    pub tactical: String,
    pub perks: [String; 3],

    pub deathstreak: String,
    pub camos: [String; 2],
}

impl Default for HostClassLoadouts {
    fn default() -> Self {
        Self {
            slots: crate::showcase_classes()
                .iter()
                .take(5)
                .map(HostClassSlot::from)
                .collect(),
        }
    }
}

#[derive(Component)]
pub struct UiCamera;

#[derive(Component, Clone)]
pub struct DisplayEncodedCamera;

pub type Headless = crate::FrameValue<runtime_contracts::session::Headless>;
#[allow(non_upper_case_globals)]
pub const Headless: Headless = crate::FrameValue {
    value: runtime_contracts::session::Headless,
};

pub type LoadCinematicPlaying = crate::FrameValue<runtime_contracts::session::LoadCinematicPlaying>;
#[allow(non_upper_case_globals)]
pub const LoadCinematicPlaying: LoadCinematicPlaying = crate::FrameValue {
    value: runtime_contracts::session::LoadCinematicPlaying,
};

pub type GamePaused = crate::FrameValue<runtime_contracts::session::GamePaused>;
#[allow(non_upper_case_globals)]
pub const GamePaused: GamePaused = crate::FrameValue {
    value: runtime_contracts::session::GamePaused,
};

pub type UiDraw = crate::FrameValue<runtime_contracts::session::UiDraw>;
#[allow(non_snake_case)]
pub fn UiDraw(value: bool) -> UiDraw {
    UiDraw::wrap(runtime_contracts::session::UiDraw(value))
}

pub type UiPointerFree = crate::FrameValue<runtime_contracts::session::UiPointerFree>;
#[allow(non_snake_case)]
pub fn UiPointerFree(value: bool) -> UiPointerFree {
    UiPointerFree::wrap(runtime_contracts::session::UiPointerFree(value))
}

pub type UiOverlayInput = crate::FrameValue<runtime_contracts::session::UiOverlayInput>;
#[allow(non_snake_case)]
pub fn UiOverlayInput(value: bool) -> UiOverlayInput {
    UiOverlayInput::wrap(runtime_contracts::session::UiOverlayInput(value))
}

pub type HudDraw = crate::FrameValue<runtime_contracts::session::HudDraw>;
#[allow(non_snake_case)]
pub fn HudDraw(value: bool) -> HudDraw {
    HudDraw::wrap(runtime_contracts::session::HudDraw(value))
}

pub type MatchRuntimeProfile = crate::FrameValue<runtime_contracts::session::MatchRuntimeProfile>;
#[allow(non_snake_case)]
pub fn MatchRuntimeProfile(value: asset_core::RuntimeProfile) -> MatchRuntimeProfile {
    MatchRuntimeProfile::wrap(runtime_contracts::session::MatchRuntimeProfile(value))
}

pub type LocalSpawnArmed = crate::FrameValue<runtime_contracts::session::LocalSpawnArmed>;
#[allow(non_snake_case)]
pub fn LocalSpawnArmed(value: bool) -> LocalSpawnArmed {
    LocalSpawnArmed::wrap(runtime_contracts::session::LocalSpawnArmed(value))
}

pub type BotNavigationReady = crate::FrameValue<runtime_contracts::session::BotNavigationReady>;
#[allow(non_snake_case)]
pub fn BotNavigationReady(value: WorldReadiness) -> BotNavigationReady {
    BotNavigationReady::wrap(runtime_contracts::session::BotNavigationReady(value))
}
