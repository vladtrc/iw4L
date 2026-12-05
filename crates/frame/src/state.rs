//! Plain-Rust shared frame state owned by the composition root.
use crate::clock::{Fixed, Real, Time, TimeUpdateStrategy, Virtual};
use crate::controller::{Gamepads, RumbleQueue};
use crate::input::{InputEvents, InputFrame, KeyResetRequest};
use crate::journal::EventJournal;
use crate::pad::{ActivePad, InputDevices, TestControllerRumble};
use crate::retire::Retiring;
use crate::scope::{LifecycleEvents, LifecycleRequests, LifecycleState, MatchScope, ScopeCensus, Timeline};
use crate::screen_effects::{ScreenBlurRequest, ScreenEffectsDvars, ScreenEffectsView};
use crate::script_notify::{CampaignLevelCalled, ExitLevelCalled};
use crate::session::{
    AppScreen, AudioListenerPose, BotNavigationReady, ClassSelectHandoff,
    HostClassLoadouts, HudDraw, HudInputView, InstalledMatch, LaunchIdentity, LaunchReport,
    LifeEnded, LifeStarted, LocalSpawnArmed, MapLoadApproved, MapLoadFailed, MatchRuntimeProfile,
    RuntimeRole, UiDraw, UiOverlayInput, UiPointerFree, ViewSubject, WorldProducts,
};
use crate::ExitRequests;
use crate::settings::GameSettings;
use crate::ui::{
    AssetFamilies, HostMatchRules, UiBindRequest, UiBindingCapture, UiExecCommand, UiMenuDvars,
    UiMenuRequest, UiPartyState, UiPlayMusic, UiPlaySound, UiQueue, UiStopMusic,
};
use crate::value::Tracked;
use crate::window::WindowRuntime;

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
    pub ui_bind_requests: UiQueue<UiBindRequest>,
    pub ui_play_sound: UiQueue<UiPlaySound>,
    pub ui_play_music: UiQueue<UiPlayMusic>,
    pub ui_stop_music: UiQueue<UiStopMusic>,
    pub ui_exec_command: UiQueue<UiExecCommand>,
    pub ui_menu_request: UiQueue<UiMenuRequest>,

    // Frame-level message journals
    pub exit_level_called: EventJournal<ExitLevelCalled>,
    pub campaign_level_called: EventJournal<CampaignLevelCalled>,
    pub life_started: EventJournal<LifeStarted>,
    pub life_ended: EventJournal<LifeEnded>,
    pub map_load_approved: EventJournal<MapLoadApproved>,
    pub map_load_failed: EventJournal<MapLoadFailed>,
    pub test_controller_rumble: EventJournal<TestControllerRumble>,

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

impl Default for FrameState {
    fn default() -> Self {
        Self {
            lifecycle: LifecycleState::default(),
            lifecycle_requests: LifecycleRequests::default(),
            lifecycle_events: LifecycleEvents::default(),
            retiring: Retiring::default(),
            scope_census: ScopeCensus::default(),
            exit: ExitRequests::default(),
            time: Time::default(),
            time_real: Time::<Real>::default(),
            time_virtual: Time::<Virtual>::default(),
            time_fixed: Time::<Fixed>::default(),
            time_strategy: TimeUpdateStrategy::default(),
            messages_ready: false,
            window: None,
            input_frame: InputFrame::default(),
            input_events: InputEvents::default(),
            key_reset: KeyResetRequest::default(),
            gamepads: Gamepads::default(),
            rumble_queue: RumbleQueue::default(),
            active_pad: ActivePad::default(),
            input_devices: InputDevices::default(),
            ui_menu_dvars: UiMenuDvars::default(),
            ui_binding_capture: UiBindingCapture::default(),
            ui_party_state: UiPartyState::default(),
            ui_bind_requests: UiQueue::default(),
            ui_play_sound: UiQueue::default(),
            ui_play_music: UiQueue::default(),
            ui_stop_music: UiQueue::default(),
            ui_exec_command: UiQueue::default(),
            ui_menu_request: UiQueue::default(),
            exit_level_called: EventJournal::default(),
            campaign_level_called: EventJournal::default(),
            life_started: EventJournal::default(),
            life_ended: EventJournal::default(),
            map_load_approved: EventJournal::default(),
            map_load_failed: EventJournal::default(),
            test_controller_rumble: EventJournal::default(),
            role: RuntimeRole::Listen,
            headless: false,
            screen: AppScreen::MainMenu,
            ui_draw: UiDraw(true),
            hud_draw: HudDraw(true),
            ui_overlay_input: UiOverlayInput(false),
            ui_pointer_free: UiPointerFree(false),
            game_paused: false,
            frontend_content_loading: false,
            load_cinematic_playing: false,
            launch_identity: None,
            launch_report: Tracked::default(),
            installed_match: None,
            installed_match_serial: 0,
            world_products: None,
            staged_world_products: None,
            match_runtime_profile: None,
            view_subject: ViewSubject::default(),
            hud_input_view: HudInputView::default(),
            class_select_handoff: ClassSelectHandoff::default(),
            host_class_loadouts: HostClassLoadouts::default(),
            host_match_rules: None,
            asset_families: None,
            settings: Tracked::default(),
            screen_effects_view: ScreenEffectsView::default(),
            screen_effects_dvars: ScreenEffectsDvars::default(),
            screen_blur_request: ScreenBlurRequest::default(),
            audio_listener_pose: AudioListenerPose::default(),
            local_spawn_armed: LocalSpawnArmed::default(),
            bot_navigation_ready: BotNavigationReady::default(),
        }
    }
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

    pub fn advance_ui_queues(&mut self) {
        self.ui_bind_requests.advance_frame();
        self.ui_play_sound.advance_frame();
        self.ui_play_music.advance_frame();
        self.ui_stop_music.advance_frame();
        self.ui_exec_command.advance_frame();
        self.ui_menu_request.advance_frame();
    }

    pub fn advance_journals(&mut self) {
        self.exit_level_called.advance();
        self.campaign_level_called.advance();
        self.life_started.advance();
        self.life_ended.advance();
        self.map_load_approved.advance();
        self.map_load_failed.advance();
        self.test_controller_rumble.advance();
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
