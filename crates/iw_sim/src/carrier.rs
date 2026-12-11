use core::fmt;
use core::ops::{Deref, DerefMut};

use playerstate_iw4::PlayerState;

use crate::frame::{
    FlatPayloadRows, collect_dropped_items, collect_players, collect_projectiles,
    collect_script_movers, player_ref,
};
use crate::gentity::ScriptMoverGentity;
use crate::identities::ScriptModelId;
use crate::input::TickInput;
use crate::snapshot::Snapshot;
use crate::world::{ClientId, SimState, Tick};

#[derive(Default)]
pub struct SimWorld {
    pub(crate) state: SimState,
    pub(crate) payloads: FlatPayloadRows,
    pub(crate) local_profile: crate::LocalPlayerProfile,
    pub(crate) local_key_bindings: crate::LocalKeyBindings,
    pub(crate) persistent_data: crate::PersistentDataStore,
    pub(crate) match_script: crate::script::MatchScript,
    pub round_script: crate::script::RoundScript,
    pub(crate) mechanics: crate::script::Mechanics,
    pub(crate) native_registry: crate::script::NativeRegistry,
    pub(crate) step_request: Option<crate::step::StepRequest>,
    pub(crate) save_memory: Option<crate::campaign_checkpoint::SaveMemory>,
    pub(crate) campaign_reload: Option<crate::campaign_reload::CampaignReload>,
    pub(crate) remote_missiles: Option<crate::remote_missile::RemoteMissiles>,
}

impl fmt::Debug for SimWorld {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SimWorld")
            .field("state", &self.state)
            .finish()
    }
}

impl Deref for SimWorld {
    type Target = SimState;

    fn deref(&self) -> &Self::Target {
        &self.state
    }
}

impl DerefMut for SimWorld {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.state
    }
}

impl SimWorld {
    pub fn campaign_reload_request(&self) -> Option<crate::CampaignReloadRequest> {
        self.campaign_reload.as_ref()?.request
    }
    pub fn prepare_campaign_checkpoint_load(
        &self,
    ) -> Result<crate::CampaignCheckpointLoad, String> {
        crate::CampaignCheckpointLoad::prepare(self)
    }

    /// Install into a freshly prepared map before starting its script entries.
    /// The host must install the returned authority tick before releasing load hold.
    pub fn install_campaign_checkpoint_load(
        &mut self,
        load: &crate::CampaignCheckpointLoad,
    ) -> Result<Tick, String> {
        load.install(self)
    }

    /// Last committed in-process campaign save, available for a coordinated load.
    pub fn committed_campaign_checkpoint(&self) -> Option<&crate::CampaignCheckpoint> {
        self.save_memory.as_ref()?.checkpoint()
    }

    pub fn validate_entity_lifetimes(&self) -> Result<(), String> {
        crate::frame::validate_entity_payloads(self)
    }

    pub fn entity_lifetime_summary(&self) -> String {
        let snapshot = self.entity_kernel().to_snapshot();
        let occupied = snapshot
            .slots
            .iter()
            .filter(|slot| slot.occupied.is_some())
            .count();
        let held = snapshot
            .slots
            .iter()
            .filter(|slot| {
                slot.occupied
                    .is_some_and(|slot| slot.transient_event_time_ms.is_some())
            })
            .count();
        let runtime = &self.round_script;
        let actors: Vec<_> = runtime.actors.iter().map(|(id, actor)| {
            format!("object={id} presence={:?} script={:?} mode={} animmode={:?} velocity={:?} ground={} stairs={} goal={:?} path={:?} prone_nodes={:?} prone={:?}",
                runtime.entities.get(id).and_then(|entity| entity.presence), actor.anim_script_kind,
                actor.move_mode, actor.script_anim_mode, actor.motion.velocity, actor.motion.ground, actor.motion.stairs_state,
                actor.goals.code, actor.navigation,
                actor.prone_nodes.as_ref().map(|prone| (prone.inverse_pitch, prone.nodes)), actor.prone)
        }).collect();
        format!(
            "occupied_slots = {occupied}\nevent_holds = {held}\nprojectile_payloads = {}\nitem_payloads = {}\nmover_payloads = {}\nscript_objects = {}\nscript_defined_entities = {}\nentity_consistency = {:?}\nmap_glass = {:?}\ncampaign_save = {}\n",
            collect_projectiles(self).len(),
            collect_dropped_items(self).len(),
            collect_script_movers(self).len(),
            runtime.vm.objects.len(),
            runtime
                .entities
                .keys()
                .filter(|id| runtime.script_is_defined(id))
                .count(),
            self.validate_entity_lifetimes(),
            self.content().map().glass,
            self.save_memory
                .as_ref()
                .map_or_else(|| "inactive".into(), |saves| saves.summary())
        ) + &format!(
            "actor_motion = {actors:#?}\nai_event_listeners = {:?}\n",
            runtime.ai_event_listeners
        )
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn persistent_data(&self) -> &crate::PersistentDataStore {
        &self.persistent_data
    }

    pub fn persistent_data_mut(&mut self) -> &mut crate::PersistentDataStore {
        &mut self.persistent_data
    }

    pub fn set_persistent_data(&mut self, store: crate::PersistentDataStore) {
        self.persistent_data = store;
    }

    pub fn local_player_profile(&self) -> crate::LocalPlayerProfile {
        self.local_profile
    }

    pub fn set_local_player_profile(&mut self, profile: crate::LocalPlayerProfile) {
        self.local_profile = profile;
    }

    pub fn set_local_key_bindings(&mut self, bindings: crate::LocalKeyBindings) {
        self.local_key_bindings = bindings;
    }

    pub fn local_key_bindings(&self) -> &crate::LocalKeyBindings {
        &self.local_key_bindings
    }

    pub fn visit_projectiles(&self, visit: impl FnMut(&crate::ProjectileState)) {
        crate::frame::visit_projectiles(self, visit);
    }

    pub fn script_mover_count(&self) -> usize {
        crate::frame::script_mover_row_count(self)
    }

    pub fn visit_script_movers(&self, visit: impl FnMut(&ScriptMoverGentity)) {
        crate::frame::visit_script_movers(self, visit);
    }

    pub fn script_mover_by_number(&self, number: i32) -> Option<ScriptMoverGentity> {
        crate::frame::script_mover_by_number(self, number)
    }

    pub fn script_mover_by_id(&self, id: ScriptModelId) -> Option<ScriptMoverGentity> {
        crate::frame::script_mover_by_id(self, id)
    }

    pub fn install_gsc_program(
        &mut self,
        program: crate::script::Program,
        natives: crate::script::NativeRegistry,
        level: crate::script::LevelData,
    ) -> Result<(), crate::script::Fault> {
        crate::script::install(self, program, natives, level)
    }

    pub fn start_gsc(
        &mut self,
        name: &str,
        receiver: crate::script::Value,
        arguments: Vec<crate::script::Value>,
    ) -> Result<u64, crate::script::Fault> {
        crate::script::start(self, name, receiver, arguments)
    }

    /// Registers the local FoF floats before installing scripts on listen authority.
    pub fn register_local_presentation_dvars(&mut self, local: Option<ClientId>) {
        crate::script::host::natives::iw4::register_local_presentation_dvars(self, local);
    }

    pub fn set_gsc_dvar(&mut self, name: &str, value: &str) {
        crate::script::set_dvar(self, name, value);
    }

    pub fn gsc_realm(&self) -> Option<crate::script::FamilyId> {
        self.round_script
            .program
            .as_ref()
            .map(|program| program.rules())
    }

    pub fn set_script_archive_time(
        &mut self,
        client: ClientId,
        requested_ms: i32,
        attained_ms: i32,
    ) {
        if let Some(slot) = self.round_script.players.get_mut(&client.0)
            && slot.seat.archive_ms == requested_ms
        {
            slot.seat.archive_ms = attained_ms;
        }
    }

    pub fn script_seats(&self) -> Vec<(ClientId, crate::ScriptSeat)> {
        crate::script::script_seats(self)
    }

    pub fn take_script_fault(&mut self) -> Option<crate::script::Fault> {
        let runtime = &mut self.round_script;
        if runtime.vm.fault_reported {
            return None;
        }
        runtime.vm.fault_reported = runtime.vm.fault.is_some();
        runtime.vm.fault.clone()
    }

    pub fn spawn_brush_mover(
        &mut self,
        id: ScriptModelId,
        cmodel: u32,
        origin: [f32; 3],
        angles: [f32; 3],
    ) -> Result<i32, crate::EntityAllocError> {
        let number = self.spawn_script_mover(id, origin, angles)?;
        if let Some(mover) = self.script_mover_mut_by_number(number) {
            mover.state.index = cmodel as i32;
            mover.state.solid = entity_iw4::SCRIPT_MOVER_BMODEL_SOLID;
        }
        Ok(number)
    }

    pub fn gentity_number(&self, id: ScriptModelId) -> Option<i32> {
        self.script_mover_by_id(id).map(|mover| mover.state.number)
    }

    pub fn player(&self, id: ClientId) -> Option<&PlayerState> {
        player_ref(self, id)
    }

    pub fn visit_players(&self, visit: impl FnMut(ClientId, &PlayerState)) {
        crate::frame::visit_players(self, visit);
    }

    pub fn player_count(&self) -> usize {
        crate::frame::player_row_count(self)
    }

    pub fn retire_client(&mut self, id: ClientId) {
        if self.round_script.players.contains_key(&id.0) {
            self.round_script.disconnects.insert(id.0);
        } else {
            self.retire_client_immediate(id);
            self.persistent_data.unbind(id);
        }
    }

    pub fn snapshot(&self, tick: Tick) -> Snapshot {
        let mut snapshot = self.state.snapshot_with_dynamic_rows(
            tick,
            collect_players(self),
            collect_projectiles(self),
            collect_script_movers(self),
            collect_dropped_items(self),
            crate::script::host::audio::eq_disabled_entities(self),
        );
        crate::script::host::model_state::publish(self, &mut snapshot);
        snapshot.meta.campaign_dvars =
            crate::script::host::natives::iw4::campaign_shared_dvars(self);
        snapshot
    }

    pub fn slow_motion(&self) -> Option<crate::ScriptSlowMotion> {
        self.round_script.engine.slow_motion
    }

    pub fn cinematic(&self) -> Option<crate::ScriptCinematic> {
        self.round_script.engine.cinematic.clone()
    }

    pub fn request_round_restart(&mut self) -> Result<(), String> {
        if !self.is_running() || !self.cheats_enabled() {
            return Err("round restart needs an active match with cheats".into());
        }
        self.round_script.request_round_restart(true)
    }

    pub fn shutdown_game(&mut self) {
        self.state = SimState::new();
        crate::frame::clear_payload_rows(self);
        self.remote_missiles = None;
        crate::script::reset(self);
        self.persistent_data.clear_bindings();
    }

    pub fn hitvol_dump(&self) -> Vec<crate::world::HitvolDumpRow> {
        SimState::hitvol_dump(self, |id| player_ref(self, id).copied())
    }

    pub fn lagcomp_query_for(
        &self,
        attacker: ClientId,
        current: Tick,
    ) -> crate::bullet_collision::LagcompQuery {
        SimState::lagcomp_query_for(self, attacker, current, |id| player_ref(self, id).copied())
    }
}

pub fn step(world: &mut SimWorld, tick: Tick, input: &TickInput, msec: i32) -> crate::TickResult {
    try_step(world, tick, input, msec)
        .unwrap_or_else(|fault| panic!("GSC execution failed: {fault}"))
}

pub fn try_step(
    world: &mut SimWorld,
    tick: Tick,
    input: &TickInput,
    msec: i32,
) -> Result<crate::TickResult, crate::script::Fault> {
    crate::step::run_frame(world, tick, input.clone(), msec)
}
