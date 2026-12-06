use frame::{EventJournal, JournalCursor, RuntimeRole, Tracked};

use crate::authority::inbox::{AuthorityClock, ClientActionInbox, ClientCommandInbox};
use crate::authority::runtime::{
    AuthorityInputGate, AuthorityLoadHold, AuthorityWorld, ClientShotSamples, DumpDeathLog,
    LastAuthorityRoster, ListenFanoutCensus, NetDiagnostics, PendingAcks, PendingAuthorityInput,
    PendingConnectionFaults, PendingStepResult, ServerTick,
};
use crate::client::frame_census::UpdatePhaseCensus;
use crate::client::frame_clock::{FrameClock, GameActive, GameJoinCensus};
use crate::client::input::{ClientActionInput, LookState};
use crate::client::presentation::entities::{
    CEntityBirthCensus, CEntityRetired, CEntitySlots, SelectedEntityTick,
};
use crate::client::presentation::entity_event_dispatch::{
    AppliedEntityEventWalk, EntityBulletHit, EntityEjectBrass, EntityEventCursor, EntityEventSound,
    EntityExplosion, EntityGrenadeContact, EntityMeleeBlood, EntityMovementSound, EntityObituary,
    EntityPhysicsSphere, EntityPlayFx, EntityRumble, EntityWeaponFire, UnsupportedEntityEvents,
    WeaponFirePingBus,
};
use crate::client::presentation::presented::{
    LocalPresentClient, LocalPresentation, PresentLocalCensus, PresentedSnapshot, ViewweaponAim,
};
use crate::client::realtime::ClientRealtime;
use crate::client::runtime::{
    AcceptedImpact, BacklogStalls, ClientClock, ClientCmdTemplate, ClientPredictionState,
    ClientReliableAck, GameplaySendPacer, ImpactCursor, ImpactReconstruction, LastAdoptedSnapshot,
    LocationCursor, PendingAcceptedImpacts, PendingClientSends, PendingPelletFx,
    PendingPresentedEntityEvents, ReceivedTicks, ReliableControlEvent, RemoteProxyState,
    WeaponSelect,
};
use crate::policy::seat::ActiveKillcams;
use crate::signon::{
    ClientAdmission, DeferBootstrapApplied, DeferHostWorldReady, SignonBridgeObservation,
    SignonState,
};
use crate::transport::archive::{ArchiveBudget, FrameArchive};
use crate::transport::loopback_live::ListenLoopback;
use crate::transport::master::{
    CommunityPlayerCounts, MasterBridge, MasterBridgeState, MasterBrowser, MasterLaunchIntent,
    MasterMatchStart, PendingMasterMenuAction,
};
use crate::transport::protocol::MatchDescriptor;
use crate::transport::reliable::ReliableEventHub;
use crate::transport::udp_session::{UdpAuthorityHub, UdpClientLink};
use crate::{
    AccountSaveReceipt, ClientCollision, ClientLevel, LocalAccount, LocalCommandCapture,
    PendingGameNotify, PendingPlayerCard, PendingScoreboard, PendingSvcSounds, Scoreboard,
    SvcCardSlotCmd, SvcGameNotify, SvcHudSplash, SvcLocalSound, SvcObjective, SvcOpenMenuCmd,
    SvcScriptAudio,
};

#[derive(Default, Debug)]
pub struct DispatchedEntityEvents {
    pub retired: Vec<CEntityRetired>,
    pub event_sounds: Vec<EntityEventSound>,
    pub weapon_fires: Vec<EntityWeaponFire>,
    pub eject_brass: Vec<EntityEjectBrass>,
    pub bullet_hits: Vec<EntityBulletHit>,
    pub grenade_contacts: Vec<EntityGrenadeContact>,
    pub explosions: Vec<EntityExplosion>,
    pub rumbles: Vec<EntityRumble>,
    pub physics_spheres: Vec<EntityPhysicsSphere>,
    pub play_fx: Vec<EntityPlayFx>,
    pub obituaries: Vec<EntityObituary>,
    pub movement_sounds: Vec<EntityMovementSound>,
    pub melee_bloods: Vec<EntityMeleeBlood>,
}

impl DispatchedEntityEvents {
    pub fn is_empty(&self) -> bool {
        self.retired.is_empty()
            && self.event_sounds.is_empty()
            && self.weapon_fires.is_empty()
            && self.eject_brass.is_empty()
            && self.bullet_hits.is_empty()
            && self.grenade_contacts.is_empty()
            && self.explosions.is_empty()
            && self.rumbles.is_empty()
            && self.physics_spheres.is_empty()
            && self.play_fx.is_empty()
            && self.obituaries.is_empty()
            && self.movement_sounds.is_empty()
            && self.melee_bloods.is_empty()
    }

    pub fn clear(&mut self) {
        self.retired.clear();
        self.event_sounds.clear();
        self.weapon_fires.clear();
        self.eject_brass.clear();
        self.bullet_hits.clear();
        self.grenade_contacts.clear();
        self.explosions.clear();
        self.rumbles.clear();
        self.physics_spheres.clear();
        self.play_fx.clear();
        self.obituaries.clear();
        self.movement_sounds.clear();
        self.melee_bloods.clear();
    }
}

pub struct NetState {
    // Shared / core
    pub account_save_receipt: AccountSaveReceipt,
    pub presented: PresentedSnapshot,
    pub local_present_client: LocalPresentClient,
    pub master_match_start: MasterMatchStart,
    pub authority_clock: AuthorityClock,
    pub cmd_inbox: ClientCommandInbox,
    pub action_inbox: ClientActionInbox,
    pub reliable_hub: ReliableEventHub,
    pub defer_host_world_ready: DeferHostWorldReady,
    pub defer_bootstrap_applied: DeferBootstrapApplied,

    // Authority runtime
    pub authority_input_gate: AuthorityInputGate,
    pub authority_load_hold: AuthorityLoadHold,
    pub pending_authority_input: PendingAuthorityInput,
    pub pending_acks: PendingAcks,
    pub pending_step_result: PendingStepResult,
    pub server_tick: ServerTick,
    pub frame_archive: FrameArchive,
    pub active_killcams: ActiveKillcams,
    pub net_diagnostics: Tracked<NetDiagnostics>,
    pub client_shot_samples: ClientShotSamples,
    pub pending_svc_sounds: PendingSvcSounds,
    pub pending_player_card: PendingPlayerCard,
    pub pending_game_notify: PendingGameNotify,
    pub pending_scoreboard: PendingScoreboard,
    pub(crate) fixed_span_open: bool,
    pub listen_fanout_census: ListenFanoutCensus,
    pub dump_death_log: DumpDeathLog,
    pub last_authority_roster: LastAuthorityRoster,
    pub pending_connection_faults: PendingConnectionFaults,

    // Client runtime & presentation
    pub look_state: LookState,
    pub action_input: ClientActionInput,
    pub listen_loopback: Option<ListenLoopback>,
    pub signon: SignonState,
    pub client_admission: ClientAdmission,
    pub client_level: ClientLevel,
    pub client_collision: ClientCollision,
    pub client_prediction: Tracked<ClientPredictionState>,
    pub client_clock: ClientClock,
    pub frame_clock: FrameClock,
    pub game_active: GameActive,
    pub game_join_census: GameJoinCensus,
    pub client_realtime: ClientRealtime,
    pub received_ticks: ReceivedTicks,
    pub last_adopted: LastAdoptedSnapshot,
    pub present_local_census: PresentLocalCensus,
    pub pending_presented_entity_events: PendingPresentedEntityEvents,
    pub pending_pellet_fx: PendingPelletFx,
    pub pending_accepted_impacts: PendingAcceptedImpacts,
    pub(crate) impact_cursor: ImpactCursor,
    pub pending_client_sends: PendingClientSends,
    pub local_command_capture: LocalCommandCapture,
    pub client_cmd_template: ClientCmdTemplate,
    pub weapon_select: WeaponSelect,
    pub location_cursor: LocationCursor,
    pub client_reliable_ack: ClientReliableAck,
    pub gameplay_send_pacer: GameplaySendPacer,
    pub remote_proxy: RemoteProxyState,
    pub scoreboard: Scoreboard,
    pub update_phase_census: UpdatePhaseCensus,
    pub viewweapon_aim: ViewweaponAim,
    pub selected_entity_tick: SelectedEntityTick,
    pub centity_slots: CEntitySlots,
    pub centity_birth_census: CEntityBirthCensus,
    pub entity_event_cursor: EntityEventCursor,
    pub applied_entity_event_walk: AppliedEntityEventWalk,
    pub unsupported_entity_events: UnsupportedEntityEvents,
    pub weapon_fire_ping_bus: WeaponFirePingBus,
    pub dispatched_events: DispatchedEntityEvents,

    // Journals
    pub accepted_impacts: EventJournal<AcceptedImpact>,
    pub impact_reconstruction: EventJournal<ImpactReconstruction>,
    pub reliable_control_events: EventJournal<ReliableControlEvent>,
    pub svc_local_sounds: EventJournal<SvcLocalSound>,
    pub svc_script_audio: EventJournal<SvcScriptAudio>,
    pub svc_objectives: EventJournal<SvcObjective>,
    pub svc_card_slots: EventJournal<SvcCardSlotCmd>,
    pub svc_open_menus: EventJournal<SvcOpenMenuCmd>,
    pub svc_hud_splashes: EventJournal<SvcHudSplash>,
    pub svc_game_notifies: EventJournal<SvcGameNotify>,
    pub(crate) weapon_switch_cursor: JournalCursor,

    // Master & optional dynamic state
    pub master_launch_intent: MasterLaunchIntent,
    pub pending_master_menu_action: PendingMasterMenuAction,
    pub(crate) reported_authority_progress: Option<(u64, frame::MatchKey, sim::Tick)>,
    pub(crate) hosted_world_start: Option<(u64, frame::MatchKey)>,
    pub authority_world: Option<AuthorityWorld>,
    pub master_browser: Option<MasterBrowser>,
    pub master_bridge: Option<MasterBridge>,
    pub community_player_counts: Option<CommunityPlayerCounts>,
    pub udp_authority_hub: Option<UdpAuthorityHub>,
    pub udp_client_link: Option<UdpClientLink>,
    pub match_descriptor: Option<MatchDescriptor>,
    pub local_account: Option<LocalAccount>,
    pub archive_budget: Option<ArchiveBudget>,

    // Internal per-system state (formerly Local<T>)
    pub(crate) ingress_queue_census: Option<i64>,
    pub(crate) signon_last_installed_serial: u64,
    pub(crate) signon_bridge_observation: SignonBridgeObservation,
    pub(crate) map_load_sent: Option<(u64, u32)>,
    pub(crate) map_load_deferred: bool,
    pub(crate) map_load_withheld: bool,
    pub(crate) match_boundary_live: bool,
    pub(crate) join_link_connected: bool,
    pub(crate) backlog_stalls: BacklogStalls,
    pub(crate) master_previous_state: Option<MasterBridgeState>,
    pub(crate) master_seen_start: Option<(master_protocol::AdvertId, u32)>,
}

impl Default for NetState {
    fn default() -> Self {
        Self::new(RuntimeRole::Listen, MasterLaunchIntent::disabled())
    }
}

impl NetState {
    pub fn new(role: RuntimeRole, master_launch_intent: MasterLaunchIntent) -> Self {
        let authority_load_hold = if role == RuntimeRole::Replay {
            AuthorityLoadHold(true)
        } else {
            AuthorityLoadHold::default()
        };
        Self {
            account_save_receipt: AccountSaveReceipt::default(),
            presented: PresentedSnapshot::default(),
            local_present_client: LocalPresentClient::default(),
            master_match_start: MasterMatchStart::default(),
            authority_clock: AuthorityClock::default(),
            cmd_inbox: ClientCommandInbox::default(),
            action_inbox: ClientActionInbox::default(),
            reliable_hub: ReliableEventHub::default(),
            defer_host_world_ready: DeferHostWorldReady::from_env(),
            defer_bootstrap_applied: DeferBootstrapApplied::from_env(),
            authority_input_gate: AuthorityInputGate::default(),
            authority_load_hold,
            pending_authority_input: PendingAuthorityInput::default(),
            pending_acks: PendingAcks::default(),
            pending_step_result: PendingStepResult::default(),
            server_tick: ServerTick::default(),
            frame_archive: FrameArchive::default(),
            active_killcams: ActiveKillcams::default(),
            net_diagnostics: Tracked::default(),
            client_shot_samples: ClientShotSamples::default(),
            pending_svc_sounds: PendingSvcSounds::default(),
            pending_player_card: PendingPlayerCard::default(),
            pending_game_notify: PendingGameNotify::default(),
            pending_scoreboard: PendingScoreboard::default(),
            fixed_span_open: false,
            listen_fanout_census: ListenFanoutCensus::default(),
            dump_death_log: DumpDeathLog::default(),
            last_authority_roster: LastAuthorityRoster::default(),
            pending_connection_faults: PendingConnectionFaults::default(),
            look_state: LookState::default(),
            action_input: ClientActionInput::default(),
            listen_loopback: role.runs_client().then(ListenLoopback::default),
            signon: SignonState::default(),
            client_admission: ClientAdmission::default(),
            client_level: ClientLevel::default(),
            client_collision: ClientCollision::default(),
            client_prediction: Tracked::default(),
            client_clock: ClientClock::default(),
            frame_clock: FrameClock::default(),
            game_active: GameActive::default(),
            game_join_census: GameJoinCensus::default(),
            client_realtime: ClientRealtime::default(),
            received_ticks: ReceivedTicks::default(),
            last_adopted: LastAdoptedSnapshot::default(),
            present_local_census: PresentLocalCensus::default(),
            pending_presented_entity_events: PendingPresentedEntityEvents::default(),
            pending_pellet_fx: PendingPelletFx::default(),
            pending_accepted_impacts: PendingAcceptedImpacts::default(),
            impact_cursor: ImpactCursor::default(),
            pending_client_sends: PendingClientSends::default(),
            local_command_capture: LocalCommandCapture::default(),
            client_cmd_template: ClientCmdTemplate::default(),
            weapon_select: WeaponSelect::default(),
            location_cursor: LocationCursor::default(),
            client_reliable_ack: ClientReliableAck::default(),
            gameplay_send_pacer: GameplaySendPacer::default(),
            remote_proxy: RemoteProxyState::default(),
            scoreboard: Scoreboard::default(),
            update_phase_census: UpdatePhaseCensus::default(),
            viewweapon_aim: ViewweaponAim::default(),
            selected_entity_tick: SelectedEntityTick::default(),
            centity_slots: CEntitySlots::default(),
            centity_birth_census: CEntityBirthCensus::default(),
            entity_event_cursor: EntityEventCursor::default(),
            applied_entity_event_walk: AppliedEntityEventWalk::default(),
            unsupported_entity_events: UnsupportedEntityEvents::default(),
            weapon_fire_ping_bus: WeaponFirePingBus::default(),
            dispatched_events: DispatchedEntityEvents::default(),
            accepted_impacts: EventJournal::default(),
            impact_reconstruction: EventJournal::default(),
            reliable_control_events: EventJournal::default(),
            svc_local_sounds: EventJournal::default(),
            svc_script_audio: EventJournal::default(),
            svc_objectives: EventJournal::default(),
            svc_card_slots: EventJournal::default(),
            svc_open_menus: EventJournal::default(),
            svc_hud_splashes: EventJournal::default(),
            svc_game_notifies: EventJournal::default(),
            weapon_switch_cursor: JournalCursor::default(),
            master_launch_intent,
            pending_master_menu_action: PendingMasterMenuAction::default(),
            reported_authority_progress: None,
            hosted_world_start: None,
            authority_world: None,
            master_browser: None,
            master_bridge: None,
            community_player_counts: None,
            udp_authority_hub: None,
            udp_client_link: None,
            match_descriptor: None,
            local_account: None,
            archive_budget: None,
            ingress_queue_census: None,
            signon_last_installed_serial: 0,
            signon_bridge_observation: SignonBridgeObservation::default(),
            map_load_sent: None,
            map_load_deferred: false,
            map_load_withheld: false,
            match_boundary_live: false,
            join_link_connected: false,
            backlog_stalls: BacklogStalls::default(),
            master_previous_state: None,
            master_seen_start: None,
        }
    }

    pub fn local_presentation(&self) -> LocalPresentation<'_> {
        LocalPresentation {
            presented: &self.presented,
            local: &self.local_present_client,
        }
    }

    pub fn advance_journals(&mut self) {
        self.accepted_impacts.advance();
        self.impact_reconstruction.advance();
        self.reliable_control_events.advance();
        self.svc_local_sounds.advance();
        self.svc_script_audio.advance();
        self.svc_objectives.advance();
        self.svc_card_slots.advance();
        self.svc_open_menus.advance();
        self.svc_hud_splashes.advance();
        self.svc_game_notifies.advance();
    }

    pub fn exit_timeline_scope(&mut self, role: RuntimeRole) {
        if role.runs_client() {
            self.presented.clear();
            self.reliable_control_events.clear();
        }
        self.frame_clock = FrameClock::default();
        self.game_active = GameActive::default();
        self.game_join_census = GameJoinCensus::default();
        self.last_adopted = LastAdoptedSnapshot::default();
        self.present_local_census = PresentLocalCensus::default();
        self.pending_presented_entity_events = PendingPresentedEntityEvents::default();
        self.pending_pellet_fx = PendingPelletFx::default();
        self.pending_accepted_impacts = PendingAcceptedImpacts::default();
        self.impact_cursor = ImpactCursor::default();
        self.remote_proxy = RemoteProxyState::default();
        self.scoreboard = Scoreboard::default();
        self.selected_entity_tick = SelectedEntityTick::default();
        self.centity_slots = CEntitySlots::default();
        self.centity_birth_census = CEntityBirthCensus::default();
        self.entity_event_cursor = EntityEventCursor::default();
        self.dispatched_events.clear();
        self.accepted_impacts.clear();
        self.impact_reconstruction.clear();
        self.svc_local_sounds.clear();
        self.svc_script_audio.clear();
        self.svc_objectives.clear();
        self.svc_card_slots.clear();
        self.svc_open_menus.clear();
        self.svc_hud_splashes.clear();
        self.svc_game_notifies.clear();
    }

    pub fn enter_timeline_scope(&mut self, role: RuntimeRole) {
        if role.runs_client() {
            self.impact_reconstruction.write(ImpactReconstruction);
        }
    }

    pub fn exit_match_scope(&mut self, role: RuntimeRole) {
        // release_match_protocol
        self.client_admission.core.retire_match();
        if let Some(hub) = self.udp_authority_hub.as_mut() {
            hub.reset_match();
        }
        if let Some(link) = self.udp_client_link.as_mut() {
            link.reset_match();
        }
        // release_authority
        self.cmd_inbox.clear();
        self.action_inbox.clear();
        self.reliable_hub.clear();
        self.last_authority_roster = LastAuthorityRoster::default();
        self.authority_input_gate = AuthorityInputGate::default();
        if let Some(mut world) = self.authority_world.take() {
            world.0.shutdown_game();
        }
        perf::instant!("sim_hold", "iw4l.sim", |ctx| {
            let (running, movers, loopback_pending): (i64, i64, i64) = (0, 0, 0);
            ctx.arg("running", running);
            ctx.arg("movers", movers);
            ctx.arg("loopback_pending", loopback_pending);
        });
        // release_client
        if role.runs_client() {
            self.action_inbox.clear();
            self.presented.clear();
            self.signon = SignonState::default();
            self.client_admission = ClientAdmission::default();
            self.reliable_control_events.clear();
            perf::instant!("cgame_hold", "iw4l.sim", |ctx| {
                let (present_choice, presented_has_ps): (&str, i64) = ("no_next", 0);
                ctx.arg("present_choice", present_choice);
                ctx.arg("presented_has_ps", presented_has_ps);
            });
        }
        // MatchScope::Live scoped resets
        self.authority_clock = AuthorityClock::default();
        self.listen_loopback = role.runs_client().then(ListenLoopback::default);
        self.pending_authority_input = PendingAuthorityInput::default();
        self.pending_acks = PendingAcks::default();
        self.pending_step_result = PendingStepResult::default();
        self.server_tick = ServerTick::default();
        self.frame_archive = FrameArchive::default();
        self.active_killcams = ActiveKillcams::default();
        self.client_shot_samples = ClientShotSamples::default();
        self.pending_svc_sounds = PendingSvcSounds::default();
        self.pending_player_card = PendingPlayerCard::default();
        self.pending_game_notify = PendingGameNotify::default();
        self.pending_scoreboard = PendingScoreboard::default();
        self.last_authority_roster = LastAuthorityRoster::default();
        self.client_level = ClientLevel::default();
        self.client_collision = ClientCollision::default();
        *self.client_prediction.get_mut() = ClientPredictionState::default();
        self.client_clock = ClientClock::default();
        self.received_ticks = ReceivedTicks::default();
        self.pending_client_sends = PendingClientSends::default();
        self.local_command_capture = LocalCommandCapture::default();
        self.weapon_select = WeaponSelect::default();
        self.client_reliable_ack = ClientReliableAck::default();
        self.gameplay_send_pacer = GameplaySendPacer::default();
        self.reported_authority_progress = None;
        self.hosted_world_start = None;
    }

    pub fn enter_match_scope(&mut self, role: RuntimeRole) {
        self.action_inbox = if role == RuntimeRole::Client {
            ClientActionInbox::remote()
        } else {
            ClientActionInbox::default()
        };
    }
}
