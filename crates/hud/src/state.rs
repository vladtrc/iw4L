use frame::JournalCursor;

use crate::blood::{BloodGpuJob, BloodOverlayLatch, HudRootVisible};
use crate::campaign_controls::StanceDisplay;
use crate::campaign_objectives::Notices;
use crate::compass::{CompassPingLatch, CompassPings};
use crate::damage_direction::DamageDirections;
use crate::expr_cache::MenuExprCache;
use crate::flash::{FlashGpuJob, FlashWhiteoutLatch};
use crate::gpu_list::{HudRasterCache, HudTessGpuFrame, HudTessPass};
use crate::hudelem::HudElemSoundLatch;
use crate::images::HudImages;
use crate::iris::{IrisLetterboxFill, IrisSprites};
use crate::killfeed::KillfeedWindow;
use crate::menus::{FrontendMenus, MenuState, ScriptMenus};
use crate::overhead_names::{OverheadNameStates, OverheadPosedModelFrame, TargetBoxSettings};
use crate::playercard::{FrontendLocalVars, PlayerCardCache, UiLocalVars};
use crate::plugin::{HudPresentStamp, HudStageStamp};
use crate::reticle::{ReticleAdsLatch, ReticleSprites};
use crate::splash::{PendingSplash, SplashSlots};
use crate::surface::Hud2dSurface;
use crate::use_hint::HintMemory;

#[derive(Clone, Copy, Default)]
pub struct HudAssets<'a> {
    pub frontend: Option<&'a assets::FrontendContent>,
    pub session: Option<&'a assets::SessionPresentation>,
    pub weapons: Option<&'a assets::PreparedWeapons>,
    pub compass: Option<&'a assets::SessionCompass>,
    pub ui_images: Option<&'a assets::ActiveUiImages>,
    pub player_data: Option<&'a sim::LocalPlayerData>,
}

#[derive(Default)]
pub struct HudState {
    pub images: HudImages,
    pub surface: Hud2dSurface,
    pub gpu_frame: HudTessGpuFrame,
    pub pending_splash: PendingSplash,
    pub overhead_names: OverheadNameStates,
    pub overhead_posed_models: OverheadPosedModelFrame,
    pub script_menus: Option<ScriptMenus>,

    pub(crate) frontend_menus: FrontendMenus,
    pub(crate) ui_local_vars: Option<UiLocalVars>,
    pub(crate) frontend_local_vars: FrontendLocalVars,
    pub(crate) pass: HudTessPass,
    pub(crate) rasters: HudRasterCache,
    pub(crate) expr_cache: MenuExprCache,
    pub(crate) root_visible: HudRootVisible,
    pub(crate) present_stamp: HudPresentStamp,
    pub(crate) stage_stamp: HudStageStamp,
    pub(crate) reticle_ads_latch: ReticleAdsLatch,
    pub(crate) reticle_sprites: ReticleSprites,
    pub(crate) iris_sprites: IrisSprites,
    pub(crate) iris_letterbox_fill: IrisLetterboxFill,
    pub(crate) blood_latch: BloodOverlayLatch,
    pub(crate) blood_job: BloodGpuJob,
    pub(crate) damage_directions: DamageDirections,
    pub(crate) flash_latch: FlashWhiteoutLatch,
    pub(crate) flash_job: FlashGpuJob,
    pub(crate) splash_slots: SplashSlots,
    pub(crate) killfeed: KillfeedWindow,
    pub(crate) player_card_cache: PlayerCardCache,
    pub(crate) compass_ping_latch: CompassPingLatch,
    pub(crate) compass_pings: CompassPings,
    pub(crate) hudelem_sound_latch: HudElemSoundLatch,
    pub(crate) campaign_notices: Notices,
    pub(crate) stance_display: StanceDisplay,
    pub(crate) overhead_target_settings: TargetBoxSettings,
    pub(crate) use_hint_memory: HintMemory,

    pub(crate) reticle_life_cursor: JournalCursor,
    pub(crate) blood_life_cursor: JournalCursor,
    pub(crate) flash_life_cursor: JournalCursor,
    pub(crate) damage_dir_life_cursor: JournalCursor,
    pub(crate) objectives_cursor: JournalCursor,
    pub(crate) killfeed_notify_cursor: JournalCursor,
    pub(crate) playercard_slot_cursor: JournalCursor,
    pub(crate) playercard_splash_cursor: JournalCursor,
    pub(crate) playercard_open_menu_cursor: JournalCursor,
    pub(crate) splash_cursor: JournalCursor,
    pub(crate) menus_transition_cursor: frame::TransitionCursor,
}

impl HudState {
    pub fn new() -> Self {
        let _ = crate::scorebar::milliseconds();
        Self::default()
    }

    pub fn menu_state(&self) -> MenuState<'_> {
        MenuState::new(self.script_menus.as_ref(), Some(&self.frontend_menus))
    }

    pub(crate) fn local_vars(&self) -> &UiLocalVars {
        self.ui_local_vars
            .as_ref()
            .unwrap_or(&self.frontend_local_vars.0)
    }

    pub(crate) fn local_vars_mut(&mut self) -> &mut UiLocalVars {
        self.ui_local_vars
            .as_mut()
            .unwrap_or(&mut self.frontend_local_vars.0)
    }

    pub fn enter_match_scope(&mut self) {
        self.script_menus = Some(ScriptMenus::default());
        self.ui_local_vars = Some(UiLocalVars::default());
    }

    pub fn exit_timeline_scope(&mut self) {
        self.damage_directions = DamageDirections::default();
        self.flash_latch = FlashWhiteoutLatch::default();
        self.flash_job = FlashGpuJob::default();
        self.pending_splash = PendingSplash::default();
        self.splash_slots = SplashSlots::default();
        self.killfeed = KillfeedWindow::default();
        self.compass_ping_latch = CompassPingLatch::default();
        self.compass_pings = CompassPings::default();
        self.hudelem_sound_latch = HudElemSoundLatch::default();
        self.overhead_names = OverheadNameStates::default();
        self.campaign_notices = Notices::default();
        self.stance_display = StanceDisplay::default();
    }

    pub fn exit_match_scope(&mut self) {
        self.player_card_cache = PlayerCardCache::default();
        self.ui_local_vars = None;
        self.script_menus = None;
        self.overhead_posed_models = OverheadPosedModelFrame::default();
        self.release_hud_publication();
    }

    fn release_hud_publication(&mut self) {
        self.reticle_sprites = ReticleSprites::default();
        self.iris_sprites = IrisSprites::default();
        self.iris_letterbox_fill = IrisLetterboxFill::default();
        self.rasters.mark_hidden();
        self.gpu_frame = HudTessGpuFrame::default();
        self.blood_job = BloodGpuJob::Hide;
        self.flash_job = FlashGpuJob::Hide;
    }
}
