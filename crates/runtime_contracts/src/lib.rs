//! Value-level runtime contracts shared by independent CPU services.

use master_protocol::ContentFamilies;
use std::path::PathBuf;
pub mod journal;
pub mod retire;
pub mod scope;
pub use scope::{
    LifecycleChanges, LifecycleState, LifecycleTransition, MatchScope, RoundPhase, ScopeDecision,
    ScopeRequests, TeardownReason, Timeline,
};

#[derive(Clone)]
pub struct ExitRequests(std::sync::Arc<std::sync::atomic::AtomicI32>);

impl Default for ExitRequests {
    fn default() -> Self {
        Self(std::sync::Arc::new(std::sync::atomic::AtomicI32::new(-1)))
    }
}

impl ExitRequests {
    pub fn request(&self, code: u8) {
        self.0.fetch_update(
            std::sync::atomic::Ordering::AcqRel,
            std::sync::atomic::Ordering::Acquire,
            |current| (current <= 0 || code != 0).then_some(i32::from(code)),
        ).ok();
    }

    pub fn code(&self) -> Option<i32> {
        let code = self.0.load(std::sync::atomic::Ordering::Acquire);
        (code >= 0).then_some(code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeRole {
    Listen,

    Dedicated,

    Client,

    Replay,
}

impl RuntimeRole {
    pub const fn runs_authority(self) -> bool {
        matches!(self, Self::Listen | Self::Dedicated)
    }

    pub const fn runs_client(self) -> bool {
        matches!(self, Self::Listen | Self::Client | Self::Replay)
    }
}

#[derive(Clone, Debug, Default)]
pub struct LaunchIdentity {
    pub role_label: String,
    pub games_root: PathBuf,
    pub artifacts: PathBuf,
    pub zone: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct WorldProducts(pub Option<u64>);

impl WorldProducts {
    pub fn from_walk(products_id: u64) -> Self {
        Self((products_id != 0).then_some(products_id))
    }

    pub fn same_as(self, other: Self) -> bool {
        self.0.is_some() && self == other
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MatchKey {
    pub session_id: [u8; 16],
    pub match_epoch: u32,
}

impl MatchKey {
    pub const NONE: Self = Self {
        session_id: [0; 16],
        match_epoch: 0,
    };

    pub fn new(session_id: [u8; 16], match_epoch: u32) -> Self {
        Self {
            session_id,
            match_epoch,
        }
    }

    pub fn is_none(self) -> bool {
        self.match_epoch == 0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapLoadApproved {
    pub match_key: MatchKey,
    pub zone: String,
    pub profile: Option<asset_core::RuntimeProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapLoadFailed {
    pub match_key: MatchKey,
    pub zone: String,
    pub error: String,
}

#[derive(Default, Debug)]
pub struct UiMenuDvars {
    values: std::collections::HashMap<String, String>,
    choices: std::collections::HashMap<String, Vec<(String, String)>>,
}

impl UiMenuDvars {
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        self.values.insert(name.to_ascii_lowercase(), value.into());
    }

    pub fn choices(&self, name: &str) -> Option<&[(String, String)]> {
        self.choices
            .get(&name.to_ascii_lowercase())
            .map(Vec::as_slice)
    }

    pub fn set_choices(&mut self, name: &str, choices: Vec<(String, String)>) {
        self.choices.insert(name.to_ascii_lowercase(), choices);
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.values
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetFamilies(pub ContentFamilies);

impl AssetFamilies {
    pub fn all_installed() -> Self {
        Self::from_families(
            asset_core::families()
                .iter()
                .map(|family| family.id().as_str()),
        )
    }
    pub fn settings() -> Vec<(asset_core::FamilyId, String)> {
        asset_core::families()
            .iter()
            .map(|family| family.id())
            .filter(|id| *id != asset_core::FamilyId::IW4)
            .map(|id| (id, format!("sv_assets_{}", id.as_str())))
            .collect()
    }
    pub fn from_families<'a>(families: impl IntoIterator<Item = &'a str>) -> Self {
        Self(ContentFamilies::from_families(families).expect("valid bounded family selection"))
    }
    pub fn enabled(&self, family: &str) -> bool {
        self.0.contains_family(family)
    }
    pub fn missing_notice(&self, have: &ContentFamilies) -> Option<String> {
        let missing = self.0.missing_from(have);
        if missing.is_empty() {
            return None;
        }
        let names = missing
            .iter()
            .map(|token| {
                asset_core::FamilyId::parse(token)
                    .and_then(asset_core::game_folder_family)
                    .map(|policy| format!("{} ({token})", policy.title))
                    .unwrap_or_else(|| token.to_owned())
            })
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "Missing game files:\n{names}.\n\nInstall these games and select their game folders,\nor ask the host to disable their optional asset families."
        ))
    }
    pub fn from_inventory(have: &ContentFamilies, dvars: &UiMenuDvars) -> Result<Self, String> {
        let mut enabled = Vec::new();
        if have.contains_family("iw4") {
            enabled.push("iw4".to_owned());
        }
        for (id, setting) in Self::settings() {
            let family = id.as_str();
            let env = std::env::var(format!("IW4L_ASSETS_{}", family.to_ascii_uppercase())).ok();
            let value = dvars.get(&setting).or(env.as_deref());
            let allow = match value {
                None => have.contains_family(family),
                Some("0") => false,
                Some("1") => true,
                Some(_) => return Err(format!("{setting} must be 0 or 1")),
            };
            if allow {
                if !have.contains_family(family) {
                    return Err(format!(
                        "Cannot enable {family}: game content is not installed"
                    ));
                }
                enabled.push(family.to_owned());
            }
        }
        Ok(Self(
            ContentFamilies::from_families(enabled).map_err(|error| error.to_string())?,
        ))
    }
    pub fn require_map(&self, map: &str) -> Result<(), String> {
        let family = ContentFamilies::map_family(map);
        if self.enabled(family) {
            Ok(())
        } else {
            Err(format!(
                "Map `{map}` requires disabled or missing {family} content"
            ))
        }
    }
}

pub mod screen_effects;
pub mod session;
pub mod settings;
pub mod ui;

pub mod window;

#[cfg(feature = "native-input")]
pub mod input;

#[cfg(feature = "native-input")]
pub mod controller;

pub mod frustum;
pub mod pose;

pub mod clock;

pub mod collections;

pub mod workers;
