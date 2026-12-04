use crate::MatchKey;
use std::path::PathBuf;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Headless;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum AppScreen {
    #[default]
    MainMenu,
    Loading,

    ClassSelect,
    InGame,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, Default)]
pub struct LoadCinematicPlaying;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, Default)]
pub struct GamePaused;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiDraw(pub bool);

impl Default for UiDraw {
    fn default() -> Self {
        Self(true)
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug, Clone, Copy)]
pub struct UiPointerFree(pub bool);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug, Clone, Copy)]
pub struct UiOverlayInput(pub bool);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Debug, Clone, Copy)]
pub struct HudDraw(pub bool);

impl Default for HudDraw {
    fn default() -> Self {
        Self(true)
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug)]
pub struct MatchRuntimeProfile(pub asset_core::RuntimeProfile);

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug)]
pub struct LaunchReport {
    pub zone: String,
    pub common_mp: Result<PathBuf, String>,
    pub zone_ff: Result<PathBuf, String>,

    pub sim_gap: String,

    pub prediction_metrics: Option<String>,
    pub world_report: Vec<String>,
}

impl Default for LaunchReport {
    fn default() -> Self {
        Self {
            zone: String::new(),
            common_mp: Err("not requested".into()),
            zone_ff: Err("not requested".into()),
            sim_gap: "no map load yet".into(),
            prediction_metrics: None,
            world_report: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CacWeaponOffer {
    pub key: String,
    pub item_group: Option<String>,

    pub attachments: Vec<String>,
}

impl From<String> for CacWeaponOffer {
    fn from(key: String) -> Self {
        Self {
            key,
            item_group: None,
            attachments: Vec::new(),
        }
    }
}

impl From<&str> for CacWeaponOffer {
    fn from(key: &str) -> Self {
        Self {
            key: key.to_owned(),
            item_group: None,
            attachments: Vec::new(),
        }
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default)]
pub struct ClassSelectHandoff {
    pub pending: bool,
    pub primary: Vec<CacWeaponOffer>,
    pub secondary: Vec<CacWeaponOffer>,
    pub lethal: Vec<CacWeaponOffer>,
    pub tactical: Vec<CacWeaponOffer>,
    pub excluded: Vec<(String, String)>,
    pub lock_reasons: Vec<Option<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct AdmissionKey {
    pub match_key: MatchKey,
    pub member_id: [u8; 16],
    pub connection_id: u64,
    pub bootstrap_id: u32,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledMatch {
    pub match_key: MatchKey,

    pub zone: String,

    pub spawn_count: usize,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifeStarted {
    pub client: u32,
    pub life: u32,
    pub reason: LifeStartReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifeStartReason {
    BecameAlive,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LifeEnded {
    pub client: u32,
    pub life: u32,
    pub cause: LifeEndCause,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LifeEndCause {
    LeftAlive,

    Replaced,

    Dropped,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewSubject {
    #[default]
    None,
    Own {
        client: u32,
    },
    Seat {
        viewer: u32,
        focus: Option<u32>,
    },
}

impl ViewSubject {
    pub fn in_killcam(self) -> bool {
        matches!(self, Self::Seat { .. })
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Debug, Default)]
pub struct HudInputView {
    pub use_key: Option<String>,
    pub binding_keys: std::collections::BTreeMap<String, String>,
    pub console_open: bool,
    pub script_menu_open: bool,
    pub action_slot_keys: [Option<String>; 4],
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalSpawnArmed(pub bool);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ReadinessState {
    #[default]
    Pending,
    Ready,
    Silent,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WorldReadiness {
    pub state: ReadinessState,
}

impl WorldReadiness {
    pub fn new(state: ReadinessState) -> Self {
        Self { state }
    }

    pub fn is_ready(self) -> bool {
        matches!(self.state, ReadinessState::Ready | ReadinessState::Silent)
    }

    pub fn is_failed(self) -> bool {
        self.state == ReadinessState::Failed
    }
}

/// Authority navigation is prepared while the loading screen is still active.
#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default)]
pub struct BotNavigationReady(pub WorldReadiness);
