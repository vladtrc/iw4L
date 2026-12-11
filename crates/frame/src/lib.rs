mod value;
pub use value::Tracked;
pub mod scope;
pub mod screen_effects;
pub use scope::{
    CommittedLifecycle, LifecycleChanges, LifecycleEvents, LifecycleRequests, LifecycleRuntime,
    LifecycleState, LifecycleTransition, MatchScope, RoundPhase, ScopeBoundaries, ScopeCensus,
    ScopeDecision, ScopeRequests, Timeline, TransitionCursor,
};
pub use screen_effects::{ScreenBlurRequest, ScreenEffectsDvars, ScreenEffectsView};
pub mod class_presets;
pub mod pad;
pub mod retire;
pub mod script_notify;
pub mod session;
pub mod settings;
pub mod state;
pub mod ui;

pub use class_presets::{ClassPreset, install_showcase_classes, pick_showcase, showcase_classes};
pub use pad::{ActivePad, ControllerIcon, InputDevices, TestControllerRumble};
pub use retire::{RetireRequests, RetireRequests as Retiring};
pub use scope as render_runtime;
pub mod workers;
pub use script_notify::{CampaignLevelCalled, ExitLevelCalled};
pub use session::{
    AdmissionKey, AppScreen, AudioListenerPose, BotNavigationReady, CacWeaponOffer,
    ClassSelectHandoff, HostClassLoadouts, HostClassSlot, HudDraw, HudInputView, InstalledMatch,
    LaunchIdentity, LaunchReport, LifeEndCause, LifeEnded, LifeStartReason, LifeStarted,
    LocalSpawnArmed, MapLoadApproved, MapLoadFailed, MatchKey, MatchRuntimeProfile, ReadinessState,
    RuntimeRole, TeardownReason, UiDraw, UiOverlayInput, UiPointerFree, ViewSubject, WorldProducts,
    WorldReadiness,
};
pub use settings::{DisplayResolution, GameSettings};
pub use state::FrameState;
pub use ui::{
    AssetFamilies, HostMatchRules, UiBindRequest, UiBindingCapture, UiExecCommand, UiMenuDvars,
    UiMenuKey, UiMenuRequest, UiPartyState, UiPlayMusic, UiPlaySound, UiStopMusic,
};

pub mod window;

pub mod input;

pub mod controller;

pub mod frustum;
pub mod pose;

pub use ui::{UiLayer, UiLayers};

pub mod clock;

pub mod clock_bridge;
pub mod visual_golden;

pub use asset_core::collections;

pub mod journal;
pub use journal::{EventJournal, JournalCursor};

#[derive(Clone)]
pub struct ExitRequests(std::sync::Arc<std::sync::atomic::AtomicI32>);

impl Default for ExitRequests {
    fn default() -> Self {
        Self(std::sync::Arc::new(std::sync::atomic::AtomicI32::new(-1)))
    }
}

impl ExitRequests {
    pub fn request(&self, code: u8) {
        self.0
            .try_update(
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
                |current| (current <= 0 || code != 0).then_some(i32::from(code)),
            )
            .ok();
    }

    pub fn code(&self) -> Option<i32> {
        let code = self.0.load(std::sync::atomic::Ordering::Acquire);
        (code >= 0).then_some(code)
    }
}
