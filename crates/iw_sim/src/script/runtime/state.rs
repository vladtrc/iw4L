use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;

use crate::script::host;
use crate::script::{Fault, Native, Program, StringTable, Value};

// Define the live host and the checkpoint row ownership together. Installed
// program/native/asset bindings are never copied into the mutable checkpoint.
macro_rules! round_host {
    (bindings { $( $bvis:vis $binding:ident: $bty:ty, )* }
     flat { $( $fvis:vis $flat:ident: $fty:ty, )* }
     rows { $( $vis:vis $field:ident: $ty:ty, )* }) => {
        #[derive(Clone, Debug, Default)]
        pub struct RoundScript {
            pub(crate) vm: FlatVmRows,
            $( $bvis $binding: $bty, )*
            $( $fvis $flat: $fty, )*
            $( $vis $field: $ty, )*
            pub(crate) restart: Option<Arc<host::restart::RestartPlan>>,
        }

        #[derive(Clone)]
        pub(crate) struct RoundHostCheckpoint {
            flat: Arc<[u8]>,
            rows: RoundHostRows,
            identity: RoundBindingIdentity,
        }

        #[derive(serde::Serialize)]
        struct FlatHostRefs<'a> {
            $( $flat: &'a $fty, )*
        }

        #[derive(serde::Deserialize)]
        struct FlatHostRows {
            $( $flat: $fty, )*
        }

        #[derive(Clone)]
        struct RoundHostRows {
            $( $field: $ty, )*
        }

        impl RoundScript {
            pub(crate) fn checkpoint_host(&self) -> Result<RoundHostCheckpoint, String> {
                let flat = crate::flat_codec::encode(b"IWHOST01", &FlatHostRefs {
                    $( $flat: &self.$flat, )*
                }).map_err(|error| error.to_string())?;
                Ok(RoundHostCheckpoint {
                    flat: flat.into(),
                    identity: RoundBindingIdentity::capture(self)?,
                    rows: RoundHostRows { $( $field: self.$field.clone(), )* },
                })
            }
        }

        impl RoundHostCheckpoint {
            pub(crate) fn prepare(&self, live: &RoundScript) -> Result<RoundScript, String> {
                let flat: FlatHostRows = crate::flat_codec::decode(b"IWHOST01", &self.flat)
                    .map_err(|error| error.to_string())?;
                let restart = self.identity.prepare(live)?;
                Ok(RoundScript {
                    vm: FlatVmRows::default(),
                    $( $binding: live.$binding.clone(), )*
                    $( $flat: flat.$flat, )*
                    $( $field: self.rows.$field.clone(), )*
                    restart,
                })
            }

            pub(crate) fn player_ids(&self) -> impl Iterator<Item = &u32> {
                self.rows.players.keys()
            }

            pub(crate) fn player_menu(&self, id: u32) -> Option<&str> {
                self.rows.players.get(&id)?.menu.as_deref()
            }
        }
    };
}

/// Only the authored identity and monotonic presentation delivery counter
/// survive independently of the current installed restart bindings.
#[derive(Clone)]
struct RoundBindingIdentity {
    program: Option<[u8; 32]>,
    profile: asset_core::RuntimeProfile,
    restart: Option<RestartIdentity>,
}

#[derive(Clone)]
struct RestartIdentity {
    authored_digest: [u8; 32],
    presentation_requests: Arc<std::sync::atomic::AtomicU64>,
}

impl RestartIdentity {
    fn digest(plan: &host::restart::RestartPlan) -> Result<[u8; 32], String> {
        use bincode::Options;
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(b"IWRESTART1");
        bincode::DefaultOptions::new()
            .with_fixint_encoding()
            .serialize_into(
                &mut digest,
                &(
                    &plan.entities,
                    &plan.path_nodes,
                    &plan.path_visibility,
                    &plan.keys,
                    &plan.absent_effects,
                    &plan.tables,
                ),
            )
            .map_err(|error| error.to_string())?;
        Ok(digest.finalize().into())
    }

    fn capture(plan: &host::restart::RestartPlan) -> Result<Self, String> {
        Ok(Self {
            authored_digest: Self::digest(plan)?,
            presentation_requests: plan.presentation_requests.clone(),
        })
    }
}

impl RoundBindingIdentity {
    fn capture(round: &RoundScript) -> Result<Self, String> {
        Ok(Self {
            program: round.program.as_ref().map(|program| program.fingerprint()),
            profile: round.profile,
            restart: round
                .restart
                .as_deref()
                .map(RestartIdentity::capture)
                .transpose()?,
        })
    }

    fn prepare(
        &self,
        live: &RoundScript,
    ) -> Result<Option<Arc<host::restart::RestartPlan>>, String> {
        if self.program != live.program.as_ref().map(|program| program.fingerprint())
            || self.profile != live.profile
        {
            return Err(
                "checkpoint program or runtime profile differs from installed bindings".into(),
            );
        }
        match (&self.restart, &live.restart) {
            (None, None) => Ok(None),
            (Some(saved), Some(installed)) => {
                if saved.authored_digest != RestartIdentity::digest(installed)? {
                    return Err("checkpoint authored level differs from installed bindings".into());
                }
                // Keep monotonic delivery identity even when the map host was
                // recreated. Every other installed binding belongs to the
                // fresh host, not a clone of the old executable environment.
                use std::sync::atomic::Ordering;
                saved.presentation_requests.fetch_max(
                    installed.presentation_requests.load(Ordering::Relaxed),
                    Ordering::Relaxed,
                );
                let mut plan = (**installed).clone();
                plan.presentation_requests = saved.presentation_requests.clone();
                Ok(Some(Arc::new(plan)))
            }
            _ => Err("checkpoint authored level differs from installed bindings".into()),
        }
    }
}

round_host! {
    bindings {
        pub(crate) anim_trees: Arc<BTreeMap<String, host::animations::ScriptAnimTree>>,
        pub(crate) profile: asset_core::RuntimeProfile,
        pub(crate) program: Option<Arc<Program>>,
        pub(crate) natives: Vec<Option<Native>>,
        pub tables: Arc<BTreeMap<String, StringTable>>,
    }
    flat {
        pub(crate) hud_slots: BTreeMap<u64, usize>,
        pub(crate) next_entity_number: i32,
        pub(crate) team_ranks: BTreeMap<u32, (i32, i32)>,
        pub(crate) ranks_sent: bool,
        pub(crate) selected_classes: BTreeMap<u32, u32>,
        pub(crate) thrown_insertions: BTreeMap<u32, (Arc<str>, u64)>,
        pub(crate) insertion_spots: Vec<([f32; 3], Arc<str>)>,
        pub(crate) disconnects: std::collections::BTreeSet<u32>,
        pub(crate) kicks: BTreeMap<u32, String>,
        pub(crate) joined: std::collections::BTreeSet<u32>,
        pub(crate) exit_level: bool,
        pub(crate) next_campaign_level: Option<String>,
        pub(crate) retired_presence: Vec<(crate::ScriptModelId, bool)>,
        pub(crate) use_held: std::collections::BTreeSet<u32>,
        pub(crate) fired_once: std::collections::BTreeSet<u64>,
        pub(crate) require_look_at: std::collections::BTreeSet<u64>,
        pub(crate) server_info: std::collections::BTreeSet<String>,
        pub(crate) server_info_defaults: BTreeMap<String, String>,
        pub(crate) missiles: BTreeMap<crate::ProjectileId, u64>,
        pub(crate) lingering: Vec<(i64, u64)>,
        retired_items: Vec<u64>,
        finishing: std::collections::BTreeSet<u64>,
        finishing_order: Vec<u64>,
        pub(crate) use_selected: BTreeMap<u32, u64>,
        pub(crate) finished: bool,
        pub(crate) pending_restart: Option<bool>,
    }
    rows {
        pub(crate) animators: BTreeMap<u64, host::animations::Animator>,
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
        pub presented: BTreeMap<&'static str, Vec<Value>>,
        pub(crate) unsupported: BTreeMap<&'static str, u64>,
        pub entities: super::ScriptTable<host::entities::ScriptEntity>,
        pub(crate) engine: host::entities::EngineState,
        pub players: BTreeMap<u32, host::players::PlayerSlot>,
        pub(crate) menu_answers: BTreeMap<u32, VecDeque<host::players::MenuAnswer>>,
        pub(crate) current_hit: Option<crate::script_player::Hit>,
        pub(crate) deaths: VecDeque<(u32, &'static str, Vec<Value>)>,
        pub(crate) shown: BTreeMap<u64, host::presence::Shown>,
        pub(crate) collision_settlement: host::presence::CollisionSettlement,
        pub(crate) blasts: Vec<host::entity_damage::ScriptBlast>,
        pub hits: Vec<host::entity_damage::ScriptHit>,
        pub(crate) grenade_touches: Vec<host::triggers::GrenadeTouch>,
        pub(crate) vehicles: BTreeMap<u64, host::vehicles::Heli>,
        pub(crate) planes: BTreeMap<u64, host::vehicles::Plane>,
        pub extensions: crate::script::extensions::RoundExtensions,
        pub(crate) restored_pers: BTreeMap<u32, host::restart::Detached>,
    }
}

/// The live VM data block; the same rows are used for checkpoint serialization.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct FlatVmRows {
    pub(crate) next_serial: u64,
    #[serde(with = "thread_rows")]
    pub(super) threads: indexmap::IndexMap<u64, crate::script::Thread>,
    pub fault: Option<Fault>,
    pub(crate) fault_reported: bool,
    pub(crate) errors: BTreeMap<(String, String), u64>,
    /// Deleted objects keep their fields until the end of their deletion frame.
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
    pub(crate) budget: usize,
    pub(crate) suspended: Vec<u64>,
    pub(crate) suspended_frames: usize,
    /// Endons that fired on suspended threads, applied when children yield.
    pub(crate) pending_unwinds: Vec<(u64, usize)>,
    pub(crate) rng: u32,
    pub(crate) pending_notifies: Vec<(Value, Arc<str>, Vec<Value>)>,
    pub(crate) signals: Vec<Arc<str>>,
}

mod thread_rows {
    use indexmap::IndexMap;
    use serde::{Deserialize, Deserializer, Serializer, ser::SerializeSeq};

    type Rows = IndexMap<u64, crate::script::Thread>;

    pub fn serialize<S: Serializer>(rows: &Rows, serializer: S) -> Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(rows.len()))?;
        for pair in rows {
            if *pair.0 != pair.1.serial {
                return Err(serde::ser::Error::custom(
                    "VM row thread identity is invalid",
                ));
            }
            seq.serialize_element(&pair)?;
        }
        seq.end()
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Rows, D::Error> {
        let mut rows = Rows::new();
        for (id, thread) in Vec::<(u64, crate::script::Thread)>::deserialize(deserializer)? {
            if id != thread.serial || rows.insert(id, thread).is_some() {
                return Err(serde::de::Error::custom(
                    "VM row thread identity is invalid",
                ));
            }
        }
        Ok(rows)
    }
}

impl RoundScript {
    pub fn encode_vm_rows(&self) -> Result<Vec<u8>, bincode::Error> {
        crate::flat_codec::encode(
            b"IWVMR001",
            &(
                self.program.as_ref().map(|program| program.fingerprint()),
                &self.vm,
            ),
        )
    }

    pub fn restore_vm_rows(&mut self, bytes: &[u8]) -> Result<(), String> {
        let (program, rows): (Option<[u8; 32]>, FlatVmRows) =
            crate::flat_codec::decode(b"IWVMR001", bytes).map_err(|error| error.to_string())?;
        if program != self.program.as_ref().map(|program| program.fingerprint()) {
            return Err("VM row program identity differs from installed program".into());
        }
        if rows.threads.values().any(|thread| {
            thread.frames.iter().any(|frame| {
                self.program
                    .as_ref()
                    .and_then(|program| program.functions.get(frame.function))
                    .is_none_or(|function| {
                        frame.pc > function.code.len() || frame.stack_base > thread.stack.len()
                    })
            })
        }) {
            return Err("VM row frame is outside the installed program".into());
        }
        self.vm = rows;
        Ok(())
    }
}

impl RoundScript {
    pub fn live(&self, id: &u64) -> bool {
        self.vm.objects.contains_key(id) && !self.vm.dead.contains(id)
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
        if self.program.is_none() || !self.vm.started || self.vm.fault.is_some() {
            return Err("no healthy started match scripts".into());
        }
        if self.finished {
            return Err("match end already requested".into());
        }
        self.finished = true;
        self.pending_restart = Some(persist);
        self.vm.signals.push(crate::script::MAP_RESTART.into());
        Ok(())
    }

    pub(crate) fn symbol(&mut self, name: &str) -> u32 {
        let program = self.program.as_ref().unwrap();
        if let Some(&id) = program.symbol_ids.get(name) {
            return id;
        }
        let next = (program.symbols.len() + self.vm.dynamic_symbols.len()) as u32;
        *self.vm.dynamic_symbols.entry(name.into()).or_insert(next)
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
