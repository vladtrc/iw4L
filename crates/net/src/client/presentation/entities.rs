use std::collections::HashMap;
use std::time::Duration;

use playerstate_iw4::{ENTITYNUM_NONE, PLAYER_CORPSE_ENTITY_BASE};
use sim::{ClientId, PlayerCorpsePool, PlayerCorpseSlot};

use crate::client::prediction_scene::PredictedItem;
use crate::client::presentation::centity_runtime::{
    CEntityRuntime, apply_existing, corpse_slot_to_entity_state, player_state_to_entity_state,
    reset_entity, shutdown_entity,
};
use crate::client::presentation::projectiles::{
    ClientPredictedProjectile, ProjectileMotion, projectile_motion_for_state,
};
use crate::{DispatchedEntityEvents, NetState};

pub const CLIENT_ENTITY_SLOT_COUNT: usize = ENTITYNUM_NONE as usize;

/// Unique monotonic identifier for a client presentation entity or predicted projectile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd)]
pub struct CEntityId(pub u64);

impl CEntityId {
    pub const PLACEHOLDER: Self = Self(0);

    pub const fn to_bits(self) -> u64 {
        self.0
    }
}

/// Emitted when a `CEntity` slot is retired or replaced by a new generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CEntityRetired {
    pub id: CEntityId,
    pub number: u16,
}

#[derive(Clone, Copy, Debug)]
pub struct CEntity {
    number: u16,
    client: Option<ClientId>,
    generation: u32,
}

impl CEntity {
    pub const fn number(&self) -> u16 {
        self.number
    }

    pub const fn generation(&self) -> u32 {
        self.generation
    }

    pub const fn client(&self) -> Option<ClientId> {
        self.client
    }
}

#[derive(Clone, Debug)]
pub struct CEntityEntry {
    pub id: CEntityId,
    pub identity: CEntity,
    pub runtime: CEntityRuntime,
    pub predicted_item: Option<PredictedItem>,
    pub projectile_motion: Option<ProjectileMotion>,
}

#[derive(Clone, Debug)]
pub struct PredictedProjectileEntry {
    pub id: CEntityId,
    pub predicted: ClientPredictedProjectile,
    pub motion: ProjectileMotion,
}

#[derive(Debug, Default, Clone)]
pub struct CEntityBirthCensus {
    pub authority_births: u32,
    pub client_births: u32,
    pub client_applies: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CEntitySyncArm {
    Authority,
    Client,
}

impl CEntityBirthCensus {
    fn note_birth(&mut self, arm: CEntitySyncArm) {
        match arm {
            CEntitySyncArm::Authority => {
                self.authority_births = self.authority_births.saturating_add(1);
            }
            CEntitySyncArm::Client => {
                self.client_births = self.client_births.saturating_add(1);
            }
        }
    }

    fn note_apply(&mut self, arm: CEntitySyncArm) {
        if arm == CEntitySyncArm::Client {
            self.client_applies = self.client_applies.saturating_add(1);
        }
    }
}

#[derive(Debug)]
pub struct CEntitySlots {
    slots: Vec<Option<CEntityEntry>>,
    by_id: HashMap<CEntityId, u16>,
    predicted_projectiles: Vec<PredictedProjectileEntry>,
    next_id: u64,
}

impl Default for CEntitySlots {
    fn default() -> Self {
        Self {
            slots: vec![None; CLIENT_ENTITY_SLOT_COUNT],
            by_id: HashMap::new(),
            predicted_projectiles: Vec::new(),
            next_id: 1,
        }
    }
}

impl CEntitySlots {
    fn alloc_id(&mut self) -> CEntityId {
        let id = CEntityId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1).max(1);
        id
    }

    pub fn entity_for_number(&self, number: u16) -> Option<CEntityId> {
        self.slots
            .get(usize::from(number))
            .and_then(|slot| slot.as_ref().map(|entry| entry.id))
    }

    pub fn entity_for_client(&self, client: ClientId) -> Option<CEntityId> {
        self.slots
            .iter()
            .flatten()
            .find(|entry| entry.identity.client == Some(client))
            .map(|entry| entry.id)
    }

    pub fn get_number(&self, number: u16) -> Option<&CEntityEntry> {
        self.slots.get(usize::from(number)).and_then(Option::as_ref)
    }

    pub fn get_number_mut(&mut self, number: u16) -> Option<&mut CEntityEntry> {
        self.slots
            .get_mut(usize::from(number))
            .and_then(Option::as_mut)
    }

    pub fn get_id(&self, id: CEntityId) -> Option<&CEntityEntry> {
        let number = *self.by_id.get(&id)?;
        self.get_number(number)
    }

    pub fn get_id_mut(&mut self, id: CEntityId) -> Option<&mut CEntityEntry> {
        let number = *self.by_id.get(&id)?;
        self.get_number_mut(number)
    }

    pub fn contains_id(&self, id: CEntityId) -> bool {
        self.by_id.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (u16, Option<ClientId>, CEntityId)> + '_ {
        self.slots.iter().enumerate().filter_map(|(number, slot)| {
            let entry = slot.as_ref()?;
            Some((number as u16, entry.identity.client, entry.id))
        })
    }

    pub fn iter_entries(&self) -> impl Iterator<Item = &CEntityEntry> + '_ {
        self.slots.iter().flatten()
    }

    pub fn iter_entries_mut(&mut self) -> impl Iterator<Item = &mut CEntityEntry> + '_ {
        self.slots.iter_mut().flatten()
    }

    pub fn iter_projectiles(
        &self,
    ) -> impl Iterator<
        Item = (
            CEntityId,
            &ProjectileMotion,
            Option<&CEntity>,
            Option<&CEntityRuntime>,
        ),
    > + '_ {
        let live = self.slots.iter().flatten().filter_map(|entry| {
            let motion = entry.projectile_motion.as_ref()?;
            Some((entry.id, motion, Some(&entry.identity), Some(&entry.runtime)))
        });
        let predicted = self
            .predicted_projectiles
            .iter()
            .map(|entry| (entry.id, &entry.motion, None, None));
        live.chain(predicted)
    }

    pub(crate) fn push_predicted_projectile(
        &mut self,
        motion: ProjectileMotion,
        predicted: ClientPredictedProjectile,
    ) -> CEntityId {
        let id = self.alloc_id();
        self.predicted_projectiles.push(PredictedProjectileEntry {
            id,
            predicted,
            motion,
        });
        id
    }

    pub(crate) fn expire_predicted_projectiles(&mut self, delta: Duration) {
        self.predicted_projectiles.retain_mut(|entry| {
            if entry.predicted.timeout.tick(delta).is_finished() {
                perf::instant!("predicted_projectile_timed_out", "iw4l.sim", |ctx| {
                    let cause = entry.predicted.cause;
                    ctx.arg("client", i64::from(cause.client.0));
                    ctx.arg("life", i64::from(cause.life.0));
                    ctx.arg("command", i64::from(cause.command.0));
                    ctx.arg("ordinal", i64::from(cause.ordinal));
                    ctx.arg("hand", i64::from(cause.hand));
                });
                false
            } else {
                true
            }
        });
    }
}

fn player_entity_number(client: ClientId) -> Option<u16> {
    let number = usize::try_from(client.0).ok()?;
    (number < CLIENT_ENTITY_SLOT_COUNT).then_some(number as u16)
}

fn snapshot_time_ms(tick: sim::Tick) -> i32 {
    crate::ServerTime::from_tick(tick).ms()
}

#[derive(Default)]
pub struct SelectedEntityTick(Option<(sim::Tick, bool)>);

pub fn sync_client_entities(net: &mut NetState) {
    let local = net.local_present_client.0;
    let archived = net.last_adopted.next().is_some_and(|snap| {
        snap.players
            .iter()
            .any(|(id, ps)| *id == local && !ps.is_live_frame())
    });
    let selected = if archived {
        net.remote_proxy
            .0
            .snapshot_at(local, net.frame_clock.time())
    } else {
        None
    };
    let next = selected.as_deref().or_else(|| net.last_adopted.next());
    let key = next.map(|snap| (snap.tick, archived));
    if archived {
        if net.selected_entity_tick.0 == key {
            return;
        }
    } else if !client_entity_sync_needed(net.last_adopted.applied_this_frame, next.is_some())
        && net.selected_entity_tick.0 == key
    {
        return;
    }
    net.selected_entity_tick.0 = key;
    let is_atlas = net.client_level.content.atlas().is_some();
    let pair_ready = net.last_adopted.snap.is_some();
    let next_owned = selected.or_else(|| net.last_adopted.next_snap.clone());
    sync_snapshot(
        &mut net.centity_slots,
        &mut net.centity_birth_census,
        &mut net.dispatched_events,
        is_atlas,
        next_owned.as_deref(),
        pair_ready,
        archived.then_some(local),
        CEntitySyncArm::Client,
        true,
    );
}

pub(crate) fn sync_authority_entities(net: &mut NetState) {
    let is_atlas = net.client_level.content.atlas().is_some();
    sync_snapshot(
        &mut net.centity_slots,
        &mut net.centity_birth_census,
        &mut net.dispatched_events,
        is_atlas,
        net.server_tick.0.as_ref().map(|tick| &tick.snapshot),
        false,
        None,
        CEntitySyncArm::Authority,
        false,
    );
}

#[derive(Clone, Copy)]
struct WantedOccupant {
    client: Option<ClientId>,
    next_state: entity_iw4::EntityState,
}

fn occupant_from_player(client: ClientId, ps: &playerstate_iw4::PlayerState) -> WantedOccupant {
    WantedOccupant {
        client: Some(client),
        next_state: player_state_to_entity_state(client, ps),
    }
}

fn occupant_from_corpse(slot: &PlayerCorpseSlot) -> WantedOccupant {
    WantedOccupant {
        client: Some(slot.victim),
        next_state: corpse_slot_to_entity_state(slot),
    }
}

fn occupant_from_replicated(es: entity_iw4::EntityState) -> WantedOccupant {
    let client = (es.e_type == entity_iw4::ET_PLAYER)
        .then(|| u32::try_from(es.client_num).ok().map(ClientId))
        .flatten();
    WantedOccupant {
        client,
        next_state: es,
    }
}

fn client_entity_sync_needed(applied_this_frame: bool, has_next: bool) -> bool {
    applied_this_frame || !has_next
}

fn replicated_entity_occupies(es: &entity_iw4::EntityState) -> bool {
    es.e_type == entity_iw4::ET_SCRIPTMOVER
        || es.e_type == entity_iw4::ET_MISSILE
        || es.e_type == entity_iw4::ET_ITEM
        || es.e_type == entity_iw4::ET_PLAYER
}

#[allow(clippy::too_many_arguments)]
fn sync_snapshot(
    slots: &mut CEntitySlots,
    census: &mut CEntityBirthCensus,
    dispatched: &mut DispatchedEntityEvents,
    is_atlas: bool,
    snapshot: Option<&sim::Snapshot>,
    pair_ready: bool,
    seated_viewer: Option<ClientId>,
    arm: CEntitySyncArm,
    match_predicted: bool,
) {
    let players = snapshot
        .map(|snapshot| snapshot.players.as_slice())
        .unwrap_or(&[]);
    let empty = PlayerCorpsePool::default();
    let corpses = snapshot
        .map(|snapshot| &snapshot.meta.corpses)
        .unwrap_or(&empty);
    let empty_entities: &[entity_iw4::EntityState] = &[];
    let entities = snapshot
        .map(|snapshot| snapshot.meta.entities.as_slice())
        .unwrap_or(empty_entities);
    let at_time_ms = snapshot
        .map(|snapshot| snapshot_time_ms(snapshot.tick))
        .unwrap_or(0);
    let generations = snapshot.map(|snapshot| &snapshot.meta.generations);
    if pair_ready {
        for entry in slots.iter_entries_mut() {
            if entry.runtime.in_next_snap() {
                entry.runtime.transition_copy_lerp();
            }
        }
    }

    let mut claimed = [false; CLIENT_ENTITY_SLOT_COUNT];
    let mut wanted: Vec<(u16, WantedOccupant)> = Vec::new();
    let mut claim = |number: u16, occupant: WantedOccupant| {
        let index = usize::from(number);
        if claimed[index] {
            diag::warn_once!(
                Net,
                "entity number {number} was claimed twice in one snapshot"
            );
            return;
        }
        claimed[index] = true;
        wanted.push((number, occupant));
    };

    for (client, ps) in players {
        if Some(*client) == seated_viewer {
            continue;
        }
        let Some(number) = player_entity_number(*client) else {
            diag::warn_once!(
                Net,
                "client {client} is outside the {slots}-slot entity-number space",
                client = client.0,
                slots = crate::CLIENT_ENTITY_SLOT_COUNT
            );
            continue;
        };
        claim(number, occupant_from_player(*client, ps));
    }

    for slot in &corpses.slots {
        if !slot.occupied || slot.entnum < PLAYER_CORPSE_ENTITY_BASE {
            continue;
        }
        let Ok(number) = u16::try_from(slot.entnum) else {
            continue;
        };
        if usize::from(number) >= CLIENT_ENTITY_SLOT_COUNT {
            continue;
        }
        claim(number, occupant_from_corpse(slot));
    }

    for es in entities {
        if !replicated_entity_occupies(es) {
            continue;
        }
        let Ok(number) = u16::try_from(es.number) else {
            continue;
        };
        if usize::from(number) >= CLIENT_ENTITY_SLOT_COUNT {
            continue;
        }
        claim(number, occupant_from_replicated(*es));
    }

    for (number, occupant) in wanted {
        let index = usize::from(number);
        let client = occupant.client;
        let next_state = occupant.next_state;
        let Some(generation) =
            generations.and_then(|generations| generations.get(usize::from(number)).copied())
        else {
            diag::warn_once!(Net, "entity {number} has no replicated generation");
            claimed[index] = false;
            continue;
        };
        let valid = slots.slots[index].as_ref().is_some_and(|entry| {
            entry.identity.number == number && entry.identity.generation == generation
        });
        if valid {
            let entry = slots.slots[index].as_mut().expect("valid slot");
            apply_existing(&mut entry.runtime, next_state, at_time_ms, is_atlas);
            entry.predicted_item = predicted_item_for_state(next_state, snapshot);
            entry.projectile_motion = projectile_motion_for_state(next_state, snapshot);
            census.note_apply(arm);
            continue;
        }
        if let Some(mut stale) = slots.slots[index].take() {
            slots.by_id.remove(&stale.id);
            perf::instant!("centity_replace", "iw4l.sim", "number" => number as u64,
            "old_generation" => stale.identity.generation() as u64, "generation" => generation as u64);
            shutdown_entity(&mut stale.runtime);
            dispatched.retired.push(CEntityRetired {
                id: stale.id,
                number: stale.identity.number(),
            });
        }
        let mut runtime = CEntityRuntime::default();
        reset_entity(&mut runtime, next_state, at_time_ms, true);
        let identity = CEntity {
            number,
            client,
            generation,
        };
        let launched_idx = (match_predicted && next_state.e_type == entity_iw4::ET_MISSILE)
            .then(|| {
                let cause = snapshot?
                    .projectiles
                    .iter()
                    .find(|p| p.entnum == next_state.number)?
                    .cause?;
                slots
                    .predicted_projectiles
                    .iter()
                    .position(|entry| entry.predicted.cause == cause)
            })
            .flatten();
        let id = match launched_idx {
            Some(pos) => {
                let matched = slots.predicted_projectiles.swap_remove(pos);
                perf::instant!("predicted_projectile_matched", "iw4l.sim", |ctx| {
                    let cause = matched.predicted.cause;
                    ctx.arg("client", i64::from(cause.client.0));
                    ctx.arg("life", i64::from(cause.life.0));
                    ctx.arg("command", i64::from(cause.command.0));
                    ctx.arg("ordinal", i64::from(cause.ordinal));
                    ctx.arg("hand", i64::from(cause.hand));
                    ctx.arg("number", i64::from(number));
                });
                matched.id
            }
            None => slots.alloc_id(),
        };
        if perf::recording() {
            perf::instant!(
                "centity_birth",
                "iw4l.sim",
                "number" => identity.number() as u64,
                "generation" => identity.generation() as u64,
                "survivors" => 0u64
            );
        }
        let predicted_item = predicted_item_for_state(next_state, snapshot);
        let projectile_motion = projectile_motion_for_state(next_state, snapshot);
        slots.by_id.insert(id, number);
        slots.slots[index] = Some(CEntityEntry {
            id,
            identity,
            runtime,
            predicted_item,
            projectile_motion,
        });
        census.note_birth(arm);
    }

    for index in 0..slots.slots.len() {
        if claimed[index] {
            continue;
        }
        if let Some(mut stale) = slots.slots[index].take() {
            slots.by_id.remove(&stale.id);
            shutdown_entity(&mut stale.runtime);
            dispatched.retired.push(CEntityRetired {
                id: stale.id,
                number: stale.identity.number(),
            });
        }
    }
}

fn predicted_item_for_state(
    state: entity_iw4::EntityState,
    snapshot: Option<&sim::Snapshot>,
) -> Option<PredictedItem> {
    if state.e_type != entity_iw4::ET_ITEM {
        return None;
    }
    let snapshot = snapshot?;
    let Some(ammo) = snapshot
        .meta
        .item_ammo
        .iter()
        .find(|ammo| ammo.entnum == state.number)
    else {
        diag::warn_once!(Net, "client item {} omitted ammo", state.number);
        return None;
    };
    let pos = entity_iw4::Trajectory {
        tr_time: state.tr_time,
        tr_type: state.tr_type,
        tr_duration: state.tr_duration,
        tr_delta: state.tr_delta,
        tr_base: state.tr_base,
    };
    Some(PredictedItem {
        item: sim::DroppedItem {
            state,
            origin: entity_iw4::evaluate_trajectory(&pos, sim::level_time_ms(snapshot.tick)),
            falling: state.tr_type == entity_iw4::TR_GRAVITY,
            clip_r: ammo.clip_r,
            clip_l: ammo.clip_l,
            stock: ammo.stock,
            scavenger: ammo.scavenger != 0,
            drop_seq: 0,
            authored: ammo.authored,
            dual_wield: ammo.dual_wield,
            alternate: ammo.alternate,
            hide_part_bits: ammo.hide_part_bits,
        },
        present: true,
        parented: ammo.parented,
    })
}
