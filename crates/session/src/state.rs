//! Plain-Rust session domain state owned by the composition root.
use crate::campaign_reload::ReloadCountdown;
use crate::content_manifest::SessionContentManifest;
use crate::life_front::LifeFrontCursors;
use crate::lifecycle::{LiveWorldIdentity, SessionSwapRequest, TeardownRequest};
use crate::match_load::PreparedMatchReady;
use crate::readiness::SessionReadinessPolicy;
use crate::scope_control::{MatchUiImages, RoundClock, ScopeControl};
use crate::startup::{PendingConsoleLines, StartupCommands};
use render_frontend::adapters::anim::dyn_ent::{DynEntPhysClip, DynEntPhysWorld};
use render_frontend::adapters::anim::killcam::AtlasClips;
use render_frontend::prepare::scene::camera::SimCamera;
use render_frontend::prepare::scene::world::WorldScene;
use render_fx::{PreparedFxCatalog, PreparedFxModels, PreparedImpactFx, PreparedTracers};

/// Render-domain resources produced by a match install, returned from
/// [`SessionState::enter_match_scope`] for the composition root to place into
/// `render_scene` and `render_anim`.
pub struct MatchRenderHandoff {
    pub sim_cam: SimCamera,
    pub dyn_ent_phys_world: DynEntPhysWorld,
    pub dyn_ent_phys_clip: DynEntPhysClip,
    pub atlas_clips: AtlasClips,
}

/// Complete typed payload staged by `match_apply` and promoted atomically across
/// `resolve_scope` and `enter_match_scope`.
pub struct StagedMatchInstall {
    pub match_key: frame::MatchKey,
    pub zone: String,
    pub spawn_count: usize,
    pub runtime_profile: asset_core::RuntimeProfile,
    pub sim_gap: String,
    pub world_report: Vec<String>,
    pub script_facts: String,
    pub kind: gamemode_iw4::GameModeKind,

    // Staged in `resolve_scope` before lifecycle commit
    pub world_products: Option<frame::WorldProducts>,
    pub world_scene: Option<WorldScene>,
    pub fx_catalog: Option<PreparedFxCatalog>,
    pub fx_models: Option<PreparedFxModels>,
    pub impact_fx: Option<PreparedImpactFx>,
    pub tracers: Option<PreparedTracers>,

    // Promoted in `enter_match_scope`
    pub ui_images: asset_material::UiImagePublication,
    pub compass: assets::SessionCompass,
    pub script_sound: audio::SessionMapScriptSound,
    pub presentation: assets::SessionPresentation,
    pub type10: assets::MatchType10SoundHints,
    pub atlas_clips: AtlasClips,
    pub model_content: assets::PreparedModelContent,
    pub dyn_ent_phys_world: DynEntPhysWorld,
    pub dyn_ent_phys_clip: DynEntPhysClip,
    pub archive_budget: net::ArchiveBudget,
    pub weapons: assets::PreparedWeapons,
    pub killstreaks: assets::prepared::PreparedKillstreaks,
    pub match_descriptor: net::MatchDescriptor,
    pub manifest: SessionContentManifest,
    pub client_level: Option<net::ClientLevel>,
    pub client_collision: Option<net::ClientCollision>,
    pub client_prediction: Option<net::ClientPredictionState>,
    pub authority_world: Option<net::AuthorityWorld>,
    pub sim_cam: SimCamera,
    pub input_gate: net::AuthorityInputGate,
    pub load_hold: net::AuthorityLoadHold,
    pub class_handoff: frame::ClassSelectHandoff,
    pub mp_progression: Option<(sim::LocalPlayerData, [asset_game::CapturedStringTable; 2])>,
    pub checkpoint_clock: Option<net::AuthorityClock>,
}

#[derive(Default)]
pub struct SessionState {
    // App-scoped state
    pub readiness_policy: SessionReadinessPolicy,
    pub frontend_content: Option<assets::FrontendContent>,
    pub active_ui_images: Option<assets::ActiveUiImages>,
    pub merged_map: Option<assets::MergedMap>,
    pub loading_screen: Option<assets::LoadingScreen>,
    pub load_runtime: assets::LoadRuntime,
    pub host_game_mode_selection: Option<sim::HostGameModeSelection>,
    pub host_cheats: sim::HostCheats,
    pub local_player_profile: sim::LocalPlayerProfile,
    pub local_key_bindings: Option<sim::LocalKeyBindings>,
    pub local_player_data: frame::Tracked<sim::LocalPlayerData>,
    pub startup_commands: StartupCommands,
    pub pending_console_lines: PendingConsoleLines,
    pub teardown_request: TeardownRequest,
    pub session_swap_request: SessionSwapRequest,
    pub scope_control: ScopeControl,

    // Loading-scoped state (MatchScope::Loading)
    pub prepared_match_sound: Option<assets::PreparedMatchSound>,
    pub(crate) prepared_match_ready: Option<PreparedMatchReady>,

    // Staged match install waiting for MatchScope::Live commit
    pub(crate) pending_install: Option<(frame::MatchKey, Box<StagedMatchInstall>)>,

    // Match-scoped state (MatchScope::Live)
    pub live_world_identity: Option<LiveWorldIdentity>,
    pub content_manifest: Option<SessionContentManifest>,
    pub(crate) match_ui_images: Option<MatchUiImages>,
    pub prepared_weapons: Option<frame::Tracked<assets::PreparedWeapons>>,
    pub prepared_killstreaks: Option<frame::Tracked<assets::prepared::PreparedKillstreaks>>,
    pub prepared_model_content: Option<frame::Tracked<assets::PreparedModelContent>>,
    pub session_compass: Option<assets::SessionCompass>,
    pub session_presentation: Option<assets::SessionPresentation>,
    pub type10_sound_hints: Option<assets::MatchType10SoundHints>,

    // Timeline-scoped state (Timeline::Live)
    pub(crate) round_clock: RoundClock,

    // Internal per-system state and cursors (formerly Local<T> / MessageReader)
    pub(crate) life_front_cursors: LifeFrontCursors,
    pub(crate) reload_countdown: ReloadCountdown,
    pub(crate) joining_class_select: bool,
    pub(crate) last_prediction_metrics_rev: u64,
    pub(crate) last_stamped_installed_serial: u64,
    pub(crate) peer_lobby_live: bool,
    pub(crate) peer_lobby_terminal_cleanup: Option<u64>,
    pub(crate) udp_peer_latched: bool,
    pub(crate) master_match_pending: Option<(net::MasterMatchOffer, bool)>,
    pub(crate) install_stage: Option<asset_transport::StageHandle>,
    pub(crate) exit_level_cursor: frame::JournalCursor,
    pub(crate) campaign_level_cursor: frame::JournalCursor,
    pub(crate) map_load_approved_cursor: frame::JournalCursor,
    pub(crate) map_load_failed_cursor: frame::JournalCursor,
}

impl SessionState {
    pub fn has_prepared_match_ready(&self) -> bool {
        self.prepared_match_ready.is_some()
    }

    pub fn exit_loading_scope(&mut self, retiring: &mut frame::Retiring) {
        self.load_runtime.cancel_pending();
        if let Some(sound) = self.prepared_match_sound.take() {
            retiring.hand_over(sound);
        }
        if let Some(ready) = self.prepared_match_ready.take() {
            retiring.hand_over(ready);
        }
        if let Some(stage) = self.install_stage.take() {
            stage.cancel();
        }
    }

    pub fn discard_staging(&mut self, retiring: &mut frame::Retiring) {
        if let Some(pending) = self.pending_install.take() {
            retiring.hand_over(pending);
        }
    }

    pub fn exit_timeline_scope(&mut self) {
        self.round_clock = RoundClock::default();
        self.life_front_cursors = LifeFrontCursors::default();
        self.reload_countdown = ReloadCountdown::default();
        self.joining_class_select = false;
    }

    pub fn exit_match_scope(&mut self, frame: &mut frame::FrameState, net: &mut net::NetState) {
        crate::lifecycle::release_match(frame, net, self);
        self.exit_timeline_scope();
        self.discard_staging(&mut frame.retiring);
        if let Some(pub_images) = self.active_ui_images.take() {
            frame.retiring.hand_over(pub_images);
        }
        if let Some(ui_images) = self.match_ui_images.take() {
            frame.retiring.hand_over(ui_images);
        }
        if let Some(manifest) = self.content_manifest.take() {
            frame.retiring.hand_over(manifest);
        }
        if let Some(weapons) = self.prepared_weapons.take() {
            frame.retiring.hand_over(weapons);
        }
        if let Some(killstreaks) = self.prepared_killstreaks.take() {
            frame.retiring.hand_over(killstreaks);
        }
        if let Some(models) = self.prepared_model_content.take() {
            frame.retiring.hand_over(models);
        }
        if let Some(compass) = self.session_compass.take() {
            frame.retiring.hand_over(compass);
        }
        if let Some(pres) = self.session_presentation.take() {
            frame.retiring.hand_over(pres);
        }
        if let Some(hints) = self.type10_sound_hints.take() {
            frame.retiring.hand_over(hints);
        }
        self.live_world_identity = None;
        net.match_descriptor = None;
        net.archive_budget = None;
    }

    pub fn enter_match_scope(
        &mut self,
        frame: &mut frame::FrameState,
        net: &mut net::NetState,
        audio: &mut audio::AudioState,
    ) -> Option<MatchRenderHandoff> {
        let Some((key, install)) = self.pending_install.take() else {
            frame
                .lifecycle_requests
                .request_scope(frame::MatchScope::Loading);
            return None;
        };
        if !crate::scope_control::accepts_install(self, net, key) {
            frame.retiring.hand_over(install);
            frame
                .lifecycle_requests
                .request_scope(frame::MatchScope::Loading);
            return None;
        }
        let install = *install;
        frame.match_runtime_profile = Some(frame::MatchRuntimeProfile(install.runtime_profile));

        if let Some((player_data, rank_tables)) = install.mp_progression {
            if let Some(catalog) = self.frontend_content.as_mut() {
                for table in rank_tables {
                    catalog.menus.insert_string_table(table);
                }
            }
            self.local_player_data.set(player_data);
        }

        self.match_ui_images = Some(MatchUiImages(install.ui_images.clone()));
        if let Some(previous) = self
            .active_ui_images
            .replace(assets::ActiveUiImages(install.ui_images))
        {
            frame.retiring.hand_over(previous);
        }

        self.session_compass = Some(install.compass);
        audio.session_map_script_sound = Some(install.script_sound);
        self.session_presentation = Some(install.presentation);
        self.type10_sound_hints = Some(install.type10);
        self.prepared_model_content = Some(frame::Tracked::new(install.model_content));
        net.archive_budget = Some(install.archive_budget);
        self.prepared_weapons = Some(frame::Tracked::new(install.weapons));
        self.prepared_killstreaks = Some(frame::Tracked::new(install.killstreaks));
        net.match_descriptor = Some(install.match_descriptor);
        self.content_manifest = Some(install.manifest);

        if let Some(level) = install.client_level {
            net.client_level = level;
        }
        if let Some(collision) = install.client_collision {
            net.client_collision = collision;
        }
        if let Some(prediction) = install.client_prediction {
            net.client_prediction.set(prediction);
        }
        if let Some(authority) = install.authority_world {
            if let Some(previous) = net.authority_world.replace(authority) {
                frame.retiring.hand_over(previous);
            }
        }
        net.authority_input_gate = install.input_gate;
        net.authority_load_hold = install.load_hold;
        if let Some(clock) = install.checkpoint_clock {
            net.authority_clock = clock;
        }
        frame.class_select_handoff = install.class_handoff;
        self.live_world_identity = Some(LiveWorldIdentity {
            match_key: install.match_key,
        });

        let probe = frame.launch_report.get_mut();
        probe.sim_gap = install.sim_gap.into();
        probe.world_report = install.world_report;

        diag::script_boundary("installed", &install.script_facts);
        if install.runtime_profile == asset_core::RuntimeProfile::Campaign {
            diag::info!(
                Sim,
                "campaign: {} — world and initial player installed; local presentation waits for admission",
                install.zone
            );
        } else {
            diag::info!(
                Sim,
                "match: {} ({}) — world installed ({} dm spawn points); class select waits for admission",
                install.kind.display_name(),
                install.kind.token(),
                install.spawn_count
            );
        }
        perf::instant!("match_installed", "iw4l.sim", |ctx| {
            let (zone, has_world): (&str, i64) = (&install.zone, 1);
            ctx.arg("zone", zone);
            ctx.arg("has_world", has_world);
        });
        frame.install_match(frame::InstalledMatch::wrap(frame::InstalledMatchValue {
            match_key: install.match_key,
            zone: install.zone,
            spawn_count: install.spawn_count,
        }));

        Some(MatchRenderHandoff {
            sim_cam: install.sim_cam,
            dyn_ent_phys_world: install.dyn_ent_phys_world,
            dyn_ent_phys_clip: install.dyn_ent_phys_clip,
            atlas_clips: install.atlas_clips,
        })
    }
}
