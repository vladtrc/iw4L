use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::script::host;
use crate::script::{Fault, Native, Program, StringTable, Value};

#[derive(Clone, Debug, Default)]
pub struct RoundScript {
    pub(crate) anim_trees: Arc<BTreeMap<String, host::animations::ScriptAnimTree>>,
    pub(crate) animators: BTreeMap<u64, host::animations::Animator>,
    pub(crate) profile: asset_core::RuntimeProfile,
    pub(crate) actors: super::ScriptTable<host::actors::Actor>,
    pub(crate) actor_corpses: host::actors::corpses::Corpses,
    pub(crate) weapon_drops: Vec<host::actors::weapon_drops::Pending>,
    pub(crate) ai_event_listeners: host::ai_events::Listeners,
    pub(crate) sentients: BTreeMap<u64, host::sentients::Sentient>,
    pub(crate) threat_groups: host::sentients::ThreatGroups,
    pub(crate) spawners: BTreeMap<u64, host::spawners::Spawner>,
    pub(crate) command_notifies: Vec<host::commands::CommandNotify>,
    pub(crate) path_nodes: host::path_nodes::PathNodes,
    pub(crate) bad_places: host::actors::bad_places::BadPlaces,
    pub(crate) program: Option<Arc<Program>>,
    pub(crate) natives: Vec<Option<Native>>,
    pub(crate) next_serial: u64,
    pub(super) threads: indexmap::IndexMap<u64, crate::script::Thread>,
    pub fault: Option<Fault>,
    pub(crate) fault_reported: bool,
    pub(crate) errors: BTreeMap<(String, String), u64>,
    /// Deleted entities scripts may still hold. They keep their fields until
    /// the end of the frame that deleted them, then read as undefined.
    pub(crate) dead: std::collections::BTreeSet<u64>,
    pub(crate) dying: Vec<u64>,
    pub(crate) last_tick: Option<crate::Tick>,
    pub(crate) started: bool,
    pub(crate) objects: super::ScriptTable<BTreeMap<u32, Value>>,
    pub(crate) next_object: u64,
    pub(crate) arrays: BTreeMap<u64, super::ArrayValues>,
    pub(crate) dynamic_symbols: BTreeMap<Arc<str>, u32>,
    pub(crate) buckets: BTreeMap<i64, VecDeque<u64>>,
    pub(crate) spawned: Vec<u64>,
    pub(crate) waiters: Vec<crate::script::Waiter>,
    pub(crate) loading: bool,
    pub presented: BTreeMap<&'static str, Vec<Value>>,
    pub(crate) unsupported: BTreeMap<&'static str, u64>,
    pub(crate) budget: usize,
    pub(crate) suspended: Vec<u64>,
    pub(crate) suspended_frames: usize,
    /// Endons that fired on a suspended thread; applied when its child yields.
    pub(crate) pending_unwinds: Vec<(u64, usize)>,
    pub entities: super::ScriptTable<host::entities::ScriptEntity>,
    pub(crate) hud_slots: BTreeMap<u64, usize>,
    pub(crate) next_entity_number: i32,
    pub tables: Arc<BTreeMap<String, StringTable>>,
    pub(crate) rng: u32,
    pub(crate) pending_notifies: Vec<(Value, Arc<str>, Vec<Value>)>,
    pub(crate) signals: Vec<Arc<str>>,
    pub(crate) engine: host::entities::EngineState,
    pub players: BTreeMap<u32, host::players::PlayerSlot>,
    pub(crate) menu_answers: BTreeMap<u32, VecDeque<host::players::MenuAnswer>>,
    pub(crate) team_ranks: BTreeMap<u32, (i32, i32)>,
    pub(crate) ranks_sent: bool,
    pub(crate) selected_classes: BTreeMap<u32, u32>,
    pub(crate) thrown_insertions: BTreeMap<u32, (Arc<str>, u64)>,
    pub(crate) insertion_spots: Vec<([f32; 3], Arc<str>)>,
    pub(crate) disconnects: std::collections::BTreeSet<u32>,
    pub(crate) kicks: BTreeMap<u32, String>,
    pub(crate) joined: std::collections::BTreeSet<u32>,
    pub(crate) current_hit: Option<crate::script_player::Hit>,
    pub(crate) deaths: VecDeque<(u32, &'static str, Vec<Value>)>,
    pub(crate) exit_level: bool,
    pub(crate) next_campaign_level: Option<String>,
    pub(crate) shown: BTreeMap<u64, host::presence::Shown>,
    pub(crate) collision_settlement: host::presence::CollisionSettlement,
    pub(crate) retired_presence: Vec<(crate::ScriptModelId, bool)>,
    pub(crate) blasts: Vec<host::entity_damage::ScriptBlast>,
    pub hits: Vec<host::entity_damage::ScriptHit>,
    pub(crate) use_held: std::collections::BTreeSet<u32>,
    pub(crate) fired_once: std::collections::BTreeSet<u64>,
    pub(crate) require_look_at: std::collections::BTreeSet<u64>,
    pub(crate) server_info: std::collections::BTreeSet<String>,
    pub(crate) server_info_defaults: BTreeMap<String, String>,
    pub(crate) missiles: BTreeMap<crate::ProjectileId, u64>,
    pub(crate) grenade_touches: Vec<host::triggers::GrenadeTouch>,
    pub(crate) lingering: Vec<(i64, u64)>,
    retired_items: Vec<u64>,
    finishing: std::collections::BTreeSet<u64>,
    finishing_order: Vec<u64>,
    pub(crate) vehicles: BTreeMap<u64, host::vehicles::Heli>,
    pub(crate) planes: BTreeMap<u64, host::vehicles::Plane>,
    pub(crate) use_selected: BTreeMap<u32, u64>,
    pub extensions: crate::script::extensions::RoundExtensions,
    pub(crate) restart: Option<Arc<host::restart::RestartPlan>>,
    pub(crate) finished: bool,
    pub(crate) pending_restart: Option<bool>,
    pub(crate) restored_pers: BTreeMap<u32, host::restart::Detached>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct FlatVmRows {
    program: Option<[u8; 32]>,
    next_serial: u64,
    threads: Vec<(u64, crate::script::Thread)>,
    fault: Option<Fault>,
    fault_reported: bool,
    errors: BTreeMap<(String, String), u64>,
    dead: std::collections::BTreeSet<u64>,
    dying: Vec<u64>,
    last_tick: Option<crate::Tick>,
    started: bool,
    objects: BTreeMap<u64, BTreeMap<u32, Value>>,
    next_object: u64,
    arrays: BTreeMap<u64, BTreeMap<crate::script::ArrayKey, Value>>,
    dynamic_symbols: BTreeMap<Arc<str>, u32>,
    buckets: BTreeMap<i64, VecDeque<u64>>,
    spawned: Vec<u64>,
    waiters: Vec<crate::script::Waiter>,
    loading: bool,
    budget: usize,
    suspended: Vec<u64>,
    suspended_frames: usize,
    pending_unwinds: Vec<(u64, usize)>,
    rng: u32,
    pending_notifies: Vec<(Value, Arc<str>, Vec<Value>)>,
    signals: Vec<Arc<str>>,
}

impl FlatVmRows {
    pub fn encode(&self) -> Result<Vec<u8>, bincode::Error> {
        crate::flat_codec::encode(b"IWVMR001", self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, bincode::Error> {
        crate::flat_codec::decode(b"IWVMR001", bytes)
    }
}

impl RoundScript {
    pub fn flat_vm_rows(&self) -> FlatVmRows {
        FlatVmRows {
            program: self.program.as_ref().map(|program| program.fingerprint()),
            next_serial: self.next_serial,
            threads: self.threads.iter().map(|(id, thread)| (*id, thread.clone())).collect(),
            fault: self.fault.clone(),
            fault_reported: self.fault_reported,
            errors: self.errors.clone(),
            dead: self.dead.clone(),
            dying: self.dying.clone(),
            last_tick: self.last_tick,
            started: self.started,
            objects: (*self.objects).clone(),
            next_object: self.next_object,
            arrays: self.arrays.iter().map(|(id, values)| (*id, (**values).clone())).collect(),
            dynamic_symbols: self.dynamic_symbols.clone(),
            buckets: self.buckets.clone(),
            spawned: self.spawned.clone(),
            waiters: self.waiters.clone(),
            loading: self.loading,
            budget: self.budget,
            suspended: self.suspended.clone(),
            suspended_frames: self.suspended_frames,
            pending_unwinds: self.pending_unwinds.clone(),
            rng: self.rng,
            pending_notifies: self.pending_notifies.clone(),
            signals: self.signals.clone(),
        }
    }

    pub fn restore_flat_vm_rows(&mut self, rows: FlatVmRows) -> Result<(), String> {
        if rows.program != self.program.as_ref().map(|program| program.fingerprint()) {
            return Err("VM row program identity differs from installed program".into());
        }
        let mut threads = indexmap::IndexMap::with_capacity(rows.threads.len());
        for (id, thread) in rows.threads {
            if id != thread.serial || threads.contains_key(&id) {
                return Err("VM row thread identity is invalid".into());
            }
            if thread.frames.iter().any(|frame| {
                self.program.as_ref().and_then(|program| program.functions.get(frame.function))
                    .is_none_or(|function| frame.pc > function.code.len() || frame.stack_base > thread.stack.len())
            }) {
                return Err("VM row frame is outside the installed program".into());
            }
            threads.insert(id, thread);
        }
        self.next_serial = rows.next_serial;
        self.threads = threads;
        self.fault = rows.fault;
        self.fault_reported = rows.fault_reported;
        self.errors = rows.errors;
        self.dead = rows.dead;
        self.dying = rows.dying;
        self.last_tick = rows.last_tick;
        self.started = rows.started;
        self.objects = rows.objects.into();
        self.next_object = rows.next_object;
        self.arrays = rows.arrays.into_iter().map(|(id, values)| (id, values.into())).collect();
        self.dynamic_symbols = rows.dynamic_symbols;
        self.buckets = rows.buckets;
        self.spawned = rows.spawned;
        self.waiters = rows.waiters;
        self.loading = rows.loading;
        self.budget = rows.budget;
        self.suspended = rows.suspended;
        self.suspended_frames = rows.suspended_frames;
        self.pending_unwinds = rows.pending_unwinds;
        self.rng = rows.rng;
        self.pending_notifies = rows.pending_notifies;
        self.signals = rows.signals;
        Ok(())
    }

    pub(crate) fn clear_vm_rows(&mut self) {
        self.threads.clear();
        self.fault = None;
        self.errors.clear();
        self.dead.clear();
        self.dying.clear();
        self.objects = Default::default();
        self.arrays.clear();
        self.dynamic_symbols.clear();
        self.buckets.clear();
        self.spawned.clear();
        self.waiters.clear();
        self.suspended.clear();
        self.pending_unwinds.clear();
        self.pending_notifies.clear();
        self.signals.clear();
    }
}

impl RoundScript {
    pub fn live(&self, id: &u64) -> bool {
        self.objects.contains_key(id) && !self.dead.contains(id)
    }

    pub(crate) fn script_is_defined(&self, id: &u64) -> bool {
        self.live(id) && !self.finishing.contains(id)
    }

    pub(crate) fn can_receive_call(&self, id: &u64) -> bool {
        self.script_is_defined(id) && !self.retired_items.contains(id)
    }

    pub(crate) fn request_delete(&mut self, id: u64) -> bool {
        if !self.live(&id) || !self.finishing.insert(id) {
            return false;
        }
        self.finishing_order.push(id);
        true
    }

    pub(crate) fn retire_item_payload(&mut self, number: i32) {
        self.retired_items
            .extend(self.entities.iter().filter_map(|(id, entity)| {
                matches!(entity.kind, host::entities::EntityKind::Item(at) if at == number)
                    .then_some(*id)
            }));
    }

    pub(crate) fn take_retired_items(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.retired_items)
    }

    pub(crate) fn take_finishing(&mut self) -> Vec<u64> {
        self.finishing.clear();
        std::mem::take(&mut self.finishing_order)
    }

    pub(crate) fn request_round_restart(&mut self, persist: bool) -> Result<(), String> {
        if self.program.is_none() || !self.started || self.fault.is_some() {
            return Err("no healthy started match scripts".into());
        }
        if self.finished {
            return Err("match end already requested".into());
        }
        self.finished = true;
        self.pending_restart = Some(persist);
        self.signals.push(crate::script::MAP_RESTART.into());
        Ok(())
    }

    pub(crate) fn symbol(&mut self, name: &str) -> u32 {
        let program = self.program.as_ref().unwrap();
        if let Some(&id) = program.symbol_ids.get(name) {
            return id;
        }
        let next = (program.symbols.len() + self.dynamic_symbols.len()) as u32;
        *self.dynamic_symbols.entry(name.into()).or_insert(next)
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct MatchScript {
    pub(crate) precached: BTreeMap<(&'static str, String), i32>,
    pub(crate) dvars: BTreeMap<String, String>,
    pub(crate) latched_dvars: BTreeMap<String, String>,
    pub(crate) local_presentation_dvars: bool,
    pub(crate) local_presentation_client: Option<crate::ClientId>,
    pub(crate) pending_local_dvars: Vec<(crate::TargetBoxDvar, String)>,
    pub(crate) personal_classes: BTreeMap<(u32, u32), crate::ClassDef>,
    pub(crate) weapon_bridge: BTreeMap<u32, Vec<(u32, u32)>>,
    pub(crate) next_spawned_presence: u32,
    pub(crate) match_data: host::match_data::MatchData,
}
