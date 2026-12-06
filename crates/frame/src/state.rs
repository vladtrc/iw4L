//! Plain-Rust shared frame state owned by the composition root.
use crate::ExitRequests;
use crate::Retiring;
use crate::clock::{Fixed, Real, Time, TimeUpdateStrategy, Virtual};
use crate::controller::{Gamepads, RumbleQueue};
use crate::input::{InputEvents, InputFrame, KeyResetRequest};
use crate::journal::EventJournal;
use crate::pad::{ActivePad, InputDevices, TestControllerRumble};
use crate::scope::{
    LifecycleEvents, LifecycleRequests, LifecycleState, MatchScope, ScopeCensus, Timeline,
};
use crate::screen_effects::{ScreenBlurRequest, ScreenEffectsDvars, ScreenEffectsView};
use crate::script_notify::{CampaignLevelCalled, ExitLevelCalled};
use crate::session::{
    AppScreen, AudioListenerPose, BotNavigationReady, ClassSelectHandoff, HostClassLoadouts,
    HudDraw, HudInputView, InstalledMatch, LaunchIdentity, LaunchReport, LifeEnded, LifeStarted,
    LocalSpawnArmed, MapLoadApproved, MapLoadFailed, MatchRuntimeProfile, RuntimeRole, UiDraw,
    UiOverlayInput, UiPointerFree, ViewSubject, WorldProducts,
};
use crate::settings::GameSettings;
use crate::ui::{
    AssetFamilies, HostMatchRules, UiBindRequest, UiBindingCapture, UiExecCommand, UiMenuDvars,
    UiMenuRequest, UiPartyState, UiPlayMusic, UiPlaySound, UiStopMusic,
};
use crate::value::Tracked;
use crate::window::WindowRuntime;

#[derive(Default)]
pub struct FrameState {
    // Lifecycle
    pub lifecycle: LifecycleState,
    pub lifecycle_requests: LifecycleRequests,
    pub lifecycle_events: LifecycleEvents,
    pub retiring: Retiring,
    pub scope_census: ScopeCensus,
    pub exit: ExitRequests,

    // Clocks & message aging
    pub time: Time,
    pub time_real: Time<Real>,
    pub time_virtual: Time<Virtual>,
    pub time_fixed: Time<Fixed>,
    pub time_strategy: TimeUpdateStrategy,
    pub messages_ready: bool,

    // Window & Input
    pub window: Option<WindowRuntime>,
    pub input_frame: InputFrame,
    pub input_events: InputEvents,
    pub key_reset: KeyResetRequest,
    pub gamepads: Gamepads,
    pub rumble_queue: RumbleQueue,
    pub active_pad: ActivePad,
    pub input_devices: InputDevices,

    // UI contracts & queues
    pub ui_menu_dvars: UiMenuDvars,
    pub ui_binding_capture: UiBindingCapture,
    pub ui_party_state: UiPartyState,
    pub ui_bind_requests: Vec<UiBindRequest>,
    pub ui_play_sound: Vec<UiPlaySound>,
    pub ui_play_music: Vec<UiPlayMusic>,
    pub ui_stop_music: Vec<UiStopMusic>,
    pub ui_exec_command: Vec<UiExecCommand>,
    pub ui_menu_request: Vec<UiMenuRequest>,

    // Frame-level message journals
    pub exit_level_called: Vec<ExitLevelCalled>,
    pub campaign_level_called: EventJournal<CampaignLevelCalled>,
    pub life_started: EventJournal<LifeStarted>,
    pub life_ended: EventJournal<LifeEnded>,
    pub map_load_approved: EventJournal<MapLoadApproved>,
    pub map_load_failed: Vec<MapLoadFailed>,

    pub test_controller_rumble: Vec<TestControllerRumble>,

    // Session & presentation shared state
    pub role: RuntimeRole,
    pub headless: bool,
    pub screen: AppScreen,
    pub ui_draw: UiDraw,
    pub hud_draw: HudDraw,
    pub ui_overlay_input: UiOverlayInput,
    pub ui_pointer_free: UiPointerFree,
    pub game_paused: bool,
    pub frontend_content_loading: bool,
    pub load_cinematic_playing: bool,
    pub launch_identity: Option<Tracked<LaunchIdentity>>,
    pub launch_report: Tracked<LaunchReport>,
    pub installed_match: Option<InstalledMatch>,
    pub installed_match_serial: u64,
    pub world_products: Option<WorldProducts>,
    pub staged_world_products: Option<WorldProducts>,
    pub match_runtime_profile: Option<MatchRuntimeProfile>,
    pub view_subject: ViewSubject,
    pub hud_input_view: HudInputView,
    pub class_select_handoff: ClassSelectHandoff,
    pub host_class_loadouts: HostClassLoadouts,
    pub host_match_rules: Option<HostMatchRules>,
    pub asset_families: Option<AssetFamilies>,
    pub settings: Tracked<GameSettings>,

    // Match-scoped presentation state
    pub screen_effects_view: ScreenEffectsView,
    pub screen_effects_dvars: ScreenEffectsDvars,
    pub screen_blur_request: ScreenBlurRequest,
    pub audio_listener_pose: AudioListenerPose,
    pub local_spawn_armed: LocalSpawnArmed,
    pub bot_navigation_ready: BotNavigationReady,
}

impl FrameState {
    pub fn in_match(&self) -> bool {
        self.lifecycle.scope == MatchScope::Live
    }

    pub fn in_loading(&self) -> bool {
        self.lifecycle.scope == MatchScope::Loading
    }

    pub fn in_live_timeline(&self) -> bool {
        self.lifecycle.timeline == Some(Timeline::Live)
    }

    pub fn advance_journals(&mut self) {
        self.campaign_level_called.advance();
        self.life_started.advance();
        self.life_ended.advance();
        self.map_load_approved.advance();
    }

    pub fn exit_loading_scope(&mut self) {
        self.map_load_failed.clear();
    }

    pub fn exit_match_scope(&mut self) {
        if let Some(prev) = self.world_products.take() {
            self.retiring.hand_over(prev);
        }
        if let Some(prev) = self.staged_world_products.take() {
            self.retiring.hand_over(prev);
        }
        self.installed_match = None;
        self.match_runtime_profile = None;
        self.screen_effects_view = ScreenEffectsView::default();
        self.audio_listener_pose = AudioListenerPose::default();
        self.local_spawn_armed = LocalSpawnArmed::default();
        self.bot_navigation_ready = BotNavigationReady::default();
        self.exit_level_called.clear();
        self.life_started.clear();
        self.life_ended.clear();
    }

    pub fn enter_match_scope(&mut self) {
        if let Some(staged) = self.staged_world_products.take() {
            self.world_products = Some(staged);
        }
    }

    pub fn discard_staging(&mut self) {
        if let Some(staged) = self.staged_world_products.take() {
            self.retiring.hand_over(staged);
        }
    }

    pub fn install_match(&mut self, installed: InstalledMatch) {
        self.installed_match = Some(installed);
        self.installed_match_serial = self.installed_match_serial.wrapping_add(1);
    }
}
