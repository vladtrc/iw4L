use playerstate_iw4::PlayerState;
use std::sync::Arc;

use crate::carrier::SimWorld;
use crate::gentity::{EntityRunKind, ScriptMoverGentity};
use crate::identities::ScriptModelId;
use crate::item::DroppedItem;
use crate::world::{
    ClientId, FlatSimRows, PlayerBodyCheckpoint, PreparedSimRestore, SimRuntimeCheckpoint,
    SimState, Tick, blank_player_state,
};
use crate::{ClientLifecycle, ProjectileState};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum DynamicPayload {
    Projectile(ProjectileState),
    DroppedItem(DroppedItem),
    ScriptMover(ScriptMoverGentity),
}

impl DynamicPayload {
    fn identity(&self) -> (EntityRunKind, i32) {
        match self {
            Self::Projectile(row) => (EntityRunKind::Missile, row.entnum),
            Self::DroppedItem(row) => (EntityRunKind::Item, row.state.number),
            Self::ScriptMover(row) => (EntityRunKind::ScriptMover, row.state.number),
        }
    }
}

/// The live authority payload rows, indexed by entity slot and sorted client ID.
/// The checkpoint format writes these rows directly, including vacant slots.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FlatPayloadRows {
    by_number: Vec<Option<DynamicPayload>>,
    by_client: Vec<(ClientId, PlayerState)>,
}

impl FlatPayloadRows {
    fn projectiles(&self) -> impl Iterator<Item = &ProjectileState> {
        self.by_number.iter().flatten().filter_map(|row| match row {
            DynamicPayload::Projectile(row) => Some(row),
            _ => None,
        })
    }

    fn movers(&self) -> impl Iterator<Item = &ScriptMoverGentity> {
        self.by_number.iter().flatten().filter_map(|row| match row {
            DynamicPayload::ScriptMover(row) => Some(row),
            _ => None,
        })
    }

    fn items(&self) -> impl Iterator<Item = &DroppedItem> {
        self.by_number.iter().flatten().filter_map(|row| match row {
            DynamicPayload::DroppedItem(row) => Some(row),
            _ => None,
        })
    }

    // The old payload block grouped dynamic rows by type; version 2 encodes
    // the actual slot table, retaining vacant slots and exact index positions.
    pub fn encode(&self) -> Result<Vec<u8>, bincode::Error> {
        self.validate_checkpoint_rows()?;
        crate::flat_codec::encode(b"IWPAYL02", self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, bincode::Error> {
        let rows: Self = crate::flat_codec::decode(b"IWPAYL02", bytes)?;
        rows.validate_checkpoint_rows()?;
        Ok(rows)
    }

    fn validate_checkpoint_rows(&self) -> Result<(), bincode::Error> {
        let valid = self.by_number.len() <= clipmap_iw4::trace::ENTITYNUM_WORLD as usize
            && self.by_number.iter().enumerate().all(|(index, slot)| {
                slot.as_ref().is_none_or(|payload| {
                    index >= crate::gentity::GENTITY_RESERVED_COUNT as usize
                        && payload.identity().1 == index as i32
                })
            })
            && self.by_client.windows(2).all(|pair| pair[0].0 < pair[1].0);
        if !valid {
            return Err(Box::new(bincode::ErrorKind::Custom(
                "invalid payload slot rows".into(),
            )));
        }
        Ok(())
    }
}

/// A single immutable byte block owns the serializable frame state. Collision
/// history materializations remain in the in-process runtime checkpoint, not
/// in the wire data. The body rows contain identities, not asset pointers.
#[derive(Clone)]
pub(crate) struct FrameCheckpoint {
    bytes: Arc<[u8]>,
    runtime: SimRuntimeCheckpoint,
}

// The same schema supports borrowed capture and owned decode.
#[derive(serde::Serialize, serde::Deserialize)]
struct FrameRows<State, Bodies, Payloads> {
    state: State,
    bodies: Bodies,
    payloads: Payloads,
}

type OwnedFrameRows = FrameRows<FlatSimRows, PlayerBodyCheckpoint, FlatPayloadRows>;

pub(crate) struct PreparedFrameRestore {
    state: PreparedSimRestore,
    payloads: FlatPayloadRows,
}

impl FrameCheckpoint {
    pub(crate) fn capture(world: &SimWorld) -> Result<Self, String> {
        let state = world.state.flat_rows();
        let bodies = world.state.checkpoint_bodies();
        validate_frame_rows(state, &bodies, &world.payloads)?;
        let bytes = crate::flat_codec::encode(
            b"IWFRAME1",
            &FrameRows {
                state,
                bodies: &bodies,
                payloads: &world.payloads,
            },
        )
        .map_err(|error| error.to_string())?;
        Ok(Self {
            bytes: bytes.into(),
            runtime: world.state.checkpoint_runtime(),
        })
    }

    pub(crate) fn prepare(&self, world: &SimWorld) -> Result<PreparedFrameRestore, String> {
        let rows: OwnedFrameRows = crate::flat_codec::decode(b"IWFRAME1", &self.bytes)
            .map_err(|error| error.to_string())?;
        validate_frame_rows(&rows.state, &rows.bodies, &rows.payloads)?;
        let state = world
            .state
            .prepare_restore(rows.state, &rows.bodies, &self.runtime)?;
        Ok(PreparedFrameRestore {
            state,
            payloads: rows.payloads,
        })
    }
}

impl PreparedFrameRestore {
    pub(crate) fn install(self, world: &mut SimWorld) {
        world.state.install_restore(self.state);
        world.payloads = self.payloads;
        debug_assert!(validate_entity_payloads(world).is_ok());
    }
}

fn validate_frame_rows(
    state: &FlatSimRows,
    bodies: &PlayerBodyCheckpoint,
    payloads: &FlatPayloadRows,
) -> Result<(), String> {
    state
        .validate_checkpoint_rows()
        .map_err(|error| error.to_string())?;
    bodies.validate_rows().map_err(|error| error.to_string())?;
    payloads
        .validate_checkpoint_rows()
        .map_err(|error| error.to_string())?;
    validate_payload_rows(
        state.checkpoint_entity_kernel(),
        state.checkpoint_events(),
        payloads,
    )
}

impl SimWorld {
    pub fn flat_payload_rows(&self) -> &FlatPayloadRows {
        &self.payloads
    }

    pub(crate) fn missile_collision_models(&self, id: crate::ProjectileId) -> Vec<ScriptModelId> {
        self.round_script.missile_collision_models(id)
    }

    pub(crate) fn emit_script_entity_trace(&self) {
        if perf::enabled() {
            crate::script::host::trace::entities(
                &self.round_script,
                self.entity_collision_capabilities(),
            );
        }
    }

    pub(crate) fn projectile_by_number(&self, entnum: i32) -> Option<ProjectileState> {
        projectile_ref(self, entnum).copied()
    }

    pub(crate) fn projectile_mut_by_number(&mut self, entnum: i32) -> Option<&mut ProjectileState> {
        match payload_mut_by_number(self, entnum)? {
            DynamicPayload::Projectile(projectile) => Some(projectile),
            _ => None,
        }
    }

    pub(crate) fn finish_projectile(
        &mut self,
        number: i32,
        terminal: Option<(Tick, ProjectileState)>,
    ) -> Option<ProjectileState> {
        let projectile = self.projectile_by_number(number)?;
        let entity = self
            .entity_kernel()
            .current_ref(number)
            .expect("live projectile slot");
        self.finish_entity(entity, terminal);
        Some(projectile)
    }

    pub(crate) fn despawn_projectile(&mut self, number: i32) -> Option<ProjectileState> {
        self.finish_projectile(number, None)
    }

    pub(crate) fn despawn_dynamic_entity(&mut self, number: i32) -> bool {
        let Ok(reference) = self.entity_kernel().current_ref(number) else {
            return false;
        };
        if self.projectile_by_number(number).is_none()
            && self.dropped_item_by_number(number).is_none()
            && self.script_mover_by_number(number).is_none()
        {
            return false;
        }
        self.finish_entity(reference, None);
        true
    }

    fn finish_entity(
        &mut self,
        reference: crate::gentity::EntityRef,
        terminal: Option<(Tick, ProjectileState)>,
    ) {
        let slot = self
            .entity_kernel()
            .resolve(reference)
            .expect("live entity generation");
        let number = reference.number();
        let payload = take_payload_by_number(self, number).expect("live entity payload");
        let mover = match payload {
            DynamicPayload::ScriptMover(row) => Some(row.id),
            _ => None,
        };
        assert!(
            matches!(
                (slot.kind, payload),
                (EntityRunKind::Missile, DynamicPayload::Projectile(_))
                    | (EntityRunKind::Item, DynamicPayload::DroppedItem(_))
                    | (EntityRunKind::ScriptMover, DynamicPayload::ScriptMover(_))
            ),
            "entity payload does not match its slot"
        );
        if slot.kind == EntityRunKind::Item {
            self.round_script.retire_item_payload(number);
        }
        if let Some(id) = mover {
            self.remove_collision_owner(id);
        }
        match terminal {
            Some((tick, projectile)) => {
                assert_eq!(slot.kind, EntityRunKind::Missile);
                assert_eq!(projectile.entnum, number);
                self.note_dying_missile(tick, projectile);
            }
            None => self.free_dynamic_entity_number(number),
        }
    }

    pub(crate) fn validate_entity_payloads(&self) -> Result<(), String> {
        validate_entity_payloads(self)
    }

    pub(crate) fn push_projectile(&mut self, projectile: ProjectileState) {
        spawn_projectile(self, projectile);
    }

    pub(crate) fn script_mover_mut_by_number(
        &mut self,
        number: i32,
    ) -> Option<&mut ScriptMoverGentity> {
        match payload_mut_by_number(self, number)? {
            DynamicPayload::ScriptMover(mover) => Some(mover),
            _ => None,
        }
    }

    pub(crate) fn remove_script_mover_by_number(&mut self, number: i32) -> bool {
        if self.script_mover_by_number(number).is_none() {
            return false;
        }
        let entity = self
            .entity_kernel()
            .current_ref(number)
            .expect("live mover slot");
        self.finish_entity(entity, None);
        true
    }

    pub fn spawn_script_mover(
        &mut self,
        id: ScriptModelId,
        origin: [f32; 3],
        angles: [f32; 3],
    ) -> Result<i32, crate::EntityAllocError> {
        spawn_script_mover(self, id, origin, angles)
    }

    pub fn begin_script_mover_rotate_velocity(
        &mut self,
        id: ScriptModelId,
        speed: [f32; 3],
        total_time_seconds: f32,
        level_time_ms: i32,
    ) -> bool {
        begin_script_mover_rotate_velocity(self, id, speed, total_time_seconds, level_time_ms)
    }

    pub fn begin_script_movers_rotate_velocity_supplied(
        &mut self,
        speed: f32,
        level_time_ms: i32,
    ) -> usize {
        begin_script_movers_rotate_velocity_supplied(self, speed, level_time_ms)
    }

    // Clients evaluate the trajectory between snapshots; a bare base write draws as a 20 Hz step.
    pub fn set_script_mover_pose(
        &mut self,
        number: i32,
        time_ms: i32,
        origin: [f32; 3],
        angles: [f32; 3],
    ) -> bool {
        let Some(mover) = self.script_mover_mut_by_number(number) else {
            return false;
        };
        let state = &mut mover.state;
        let per_sec = 1000.0 / crate::MATCH_TICK_MS as f32;
        let consecutive = time_ms - crate::MATCH_TICK_MS as i32;
        let delta: [f32; 3] = if state.tr_time == consecutive {
            core::array::from_fn(|i| (origin[i] - state.tr_base[i]) * per_sec)
        } else {
            [0.0; 3]
        };
        let apos_delta: [f32; 3] = if state.apos_tr_time == consecutive {
            core::array::from_fn(|i| {
                math_iw4::angle_subtract(angles[i], state.apos_tr_base[i]) * per_sec
            })
        } else {
            [0.0; 3]
        };
        state.tr_type = if delta == [0.0; 3] {
            entity_iw4::TR_STATIONARY
        } else {
            entity_iw4::TR_LINEAR
        };
        state.tr_time = time_ms;
        state.tr_duration = 0;
        state.tr_base = origin;
        state.tr_delta = delta;
        state.apos_tr_type = if apos_delta == [0.0; 3] {
            entity_iw4::TR_STATIONARY
        } else {
            entity_iw4::TR_LINEAR
        };
        state.apos_tr_time = time_ms;
        state.apos_tr_duration = 0;
        state.apos_tr_base = angles;
        state.apos_tr_delta = apos_delta;
        true
    }

    pub(crate) fn dropped_item_numbers_sorted(&self) -> Vec<i32> {
        dropped_item_numbers_sorted(self)
    }

    pub(crate) fn push_dropped_item(&mut self, item: DroppedItem) {
        spawn_dropped_item(self, item);
    }

    pub(crate) fn despawn_dropped_item(&mut self, number: i32) -> Option<DroppedItem> {
        let item = self.dropped_item_by_number(number)?;
        let entity = self
            .entity_kernel()
            .current_ref(number)
            .expect("live item slot");
        self.finish_entity(entity, None);
        Some(item)
    }

    pub(crate) fn dropped_item_mut_by_number(&mut self, number: i32) -> Option<&mut DroppedItem> {
        match payload_mut_by_number(self, number)? {
            DynamicPayload::DroppedItem(item) => Some(item),
            _ => None,
        }
    }

    pub(crate) fn dropped_item_by_number(&self, number: i32) -> Option<DroppedItem> {
        dropped_item_by_number(self, number)
    }

    pub(crate) fn ensure_player(&mut self, id: ClientId) -> &mut PlayerState {
        {
            let _ = self.client_meta_mut(id);
        }
        if player_ref(self, id).is_none() {
            self.entity_kernel_mut().occupy_reserved(id.0 as i32);
            let mut ps = blank_player_state();

            ps.corpse_index = -1;
            spawn_player_row(self, id, ps);
        }
        self.player_mut(id)
            .expect("ensure_player just inserted the row")
    }

    pub(crate) fn retire_client_immediate(&mut self, id: ClientId) {
        crate::script::disconnect_player(self, id.0);
        self.state.forget_client_membership(id);
        unbind_client(self, id);
    }

    pub(crate) fn player_mut(&mut self, id: ClientId) -> Option<&mut PlayerState> {
        self.payloads
            .by_client
            .iter_mut()
            .find(|(client, _)| *client == id)
            .map(|(_, state)| state)
    }

    pub(crate) fn link_player_area(
        &mut self,
        id: ClientId,
        bounds: movement_iw4::MoveBounds,
    ) -> bool {
        let Some(origin) = self.player(id).map(|ps| ps.origin) else {
            return false;
        };
        self.state
            .link_player_area(id, origin, bounds.mins, bounds.maxs)
    }

    pub(crate) fn link_player_standing_area(&mut self, id: ClientId) -> bool {
        let Some(origin) = self.player(id).map(|ps| ps.origin) else {
            return false;
        };
        self.state.link_player_area(
            id,
            origin,
            crate::bullet_collision::PLAYER_MINS,
            crate::bullet_collision::PLAYER_MAXS,
        )
    }

    pub(crate) fn unlink_player_area(&mut self, id: ClientId) -> bool {
        self.state.unlink_player_area(id)
    }

    pub(crate) fn for_each_player_mut(
        &mut self,
        mut visit: impl FnMut(ClientId, &mut PlayerState),
    ) {
        for (client, state) in &mut self.payloads.by_client {
            visit(*client, state);
        }
    }

    pub fn set_origin(&mut self, id: ClientId, origin: [f32; 3]) -> bool {
        let old_origin = {
            let Some(ps) = self.player_mut(id) else {
                return false;
            };
            let old_origin = ps.origin;
            ps.origin = origin;
            ps.velocity = [0.0, 0.0, 0.0];
            old_origin
        };
        self.translate_player_area(
            id,
            [
                origin[0] - old_origin[0],
                origin[1] - old_origin[1],
                origin[2] - old_origin[2],
            ],
        );
        true
    }

    pub fn set_viewangles(&mut self, id: ClientId, viewangles: [f32; 3]) -> bool {
        let Some(ps) = self.player_mut(id) else {
            return false;
        };
        ps.viewangles = viewangles;
        true
    }

    pub fn gate_nudge_origin(&mut self, id: ClientId, delta: [f32; 3]) {
        if let Some(ps) = self.player_mut(id) {
            ps.origin[0] += delta[0];
            ps.origin[1] += delta[1];
            ps.origin[2] += delta[2];
            self.translate_player_area(id, delta);
        }
    }

    pub(crate) fn alive_collision_poses(
        &self,
    ) -> Vec<crate::bullet_collision::PlayerCollisionPose> {
        SimState::alive_collision_poses(self, |id| player_ref(self, id).copied())
    }

    pub(crate) fn current_sensor_trace(
        &self,
        query: crate::bullet_collision::BulletTraceQuery,
    ) -> crate::bullet_collision::TraceOutcome {
        let moved = self.player_poses_since_record(|id| player_ref(self, id).copied());
        self.bullet_trace(query, moved.as_deref())
    }

    pub(crate) fn record_collision_history(&mut self, tick: Tick, msec: i32) {
        let ids = self.client_ids_sorted();
        let copies: Vec<(ClientId, PlayerState)> = ids
            .into_iter()
            .filter_map(|id| player_ref(self, id).copied().map(|ps| (id, ps)))
            .collect();
        SimState::record_collision_history(self, tick, msec, |id| {
            copies
                .iter()
                .find(|(client, _)| *client == id)
                .map(|(_, ps)| *ps)
        });
    }

    pub(crate) fn alive_origins(&self) -> Vec<[f32; 3]> {
        self.client_ids_sorted()
            .into_iter()
            .filter(|id| {
                self.client_meta(*id)
                    .is_some_and(|meta| meta.lifecycle == ClientLifecycle::Alive)
            })
            .filter_map(|id| self.player(id).map(|ps| ps.origin))
            .collect()
    }
}

pub(crate) fn collect_players(world: &SimWorld) -> Vec<(ClientId, PlayerState)> {
    world.payloads.by_client.clone()
}

pub(crate) fn collect_projectiles(world: &SimWorld) -> Vec<ProjectileState> {
    world.payloads.projectiles().copied().collect()
}

pub(crate) fn collect_script_movers(world: &SimWorld) -> Vec<ScriptMoverGentity> {
    world.payloads.movers().copied().collect()
}

pub(crate) fn collect_dropped_items(world: &SimWorld) -> Vec<DroppedItem> {
    world.payloads.items().copied().collect()
}

pub(crate) fn visit_players(world: &SimWorld, mut visit: impl FnMut(ClientId, &PlayerState)) {
    for (id, state) in &world.payloads.by_client {
        visit(*id, state);
    }
}

pub(crate) fn visit_projectiles(world: &SimWorld, visit: impl FnMut(&ProjectileState)) {
    world.payloads.projectiles().for_each(visit);
}

pub(crate) fn visit_script_movers(world: &SimWorld, visit: impl FnMut(&ScriptMoverGentity)) {
    world.payloads.movers().for_each(visit);
}

pub(crate) fn player_row_count(world: &SimWorld) -> usize {
    world.payloads.by_client.len()
}

pub(crate) fn script_mover_row_count(world: &SimWorld) -> usize {
    script_mover_numbers_sorted(world).len()
}

pub(crate) fn script_mover_by_number(world: &SimWorld, number: i32) -> Option<ScriptMoverGentity> {
    match payload_by_number(world, number)? {
        DynamicPayload::ScriptMover(mover) => Some(*mover),
        _ => None,
    }
}

pub(crate) fn script_mover_by_id(
    world: &SimWorld,
    id: ScriptModelId,
) -> Option<ScriptMoverGentity> {
    world
        .payloads
        .movers()
        .find(|mover| mover.id == id)
        .copied()
}

pub(crate) fn clear_payload_rows(world: &mut SimWorld) {
    world.payloads = FlatPayloadRows::default();
}

fn occupancy(world: &SimWorld, number: i32) -> Option<EntityRunKind> {
    world.state.entity_kernel().occupied_kind(number)
}

fn kernel(world: &SimWorld) -> &crate::gentity::EntityKernel {
    world.state.entity_kernel()
}

fn bind_number(world: &mut SimWorld, number: i32, payload: DynamicPayload) {
    let n = usize::try_from(number).unwrap_or(0);
    if world.payloads.by_number.len() <= n {
        world.payloads.by_number.resize(n + 1, None);
    }
    world.payloads.by_number[n] = Some(payload);
}

fn take_payload_by_number(world: &mut SimWorld, number: i32) -> Option<DynamicPayload> {
    let n = usize::try_from(number).ok()?;
    world.payloads.by_number.get_mut(n)?.take()
}

fn payload_by_number(world: &SimWorld, number: i32) -> Option<&DynamicPayload> {
    world
        .payloads
        .by_number
        .get(usize::try_from(number).ok()?)?
        .as_ref()
}

fn payload_mut_by_number(world: &mut SimWorld, number: i32) -> Option<&mut DynamicPayload> {
    world
        .payloads
        .by_number
        .get_mut(usize::try_from(number).ok()?)?
        .as_mut()
}

fn bind_client(world: &mut SimWorld, id: ClientId, state: PlayerState) {
    if let Some((_, existing)) = world
        .payloads
        .by_client
        .iter_mut()
        .find(|(client, _)| *client == id)
    {
        *existing = state;
        return;
    }
    world.payloads.by_client.push((id, state));
    world.payloads.by_client.sort_by_key(|(client, _)| client.0);
}

fn unbind_client(world: &mut SimWorld, id: ClientId) {
    world.payloads.by_client.retain(|(client, _)| *client != id);
}

fn spawn_player_row(world: &mut SimWorld, client: ClientId, state: PlayerState) {
    bind_client(world, client, state);
}

fn spawn_projectile(world: &mut SimWorld, projectile: ProjectileState) {
    if occupancy(world, projectile.entnum) != Some(EntityRunKind::Missile) {
        panic!("in-flight projectile has no Missile think occupancy");
    }
    let entnum = projectile.entnum;
    bind_number(world, entnum, DynamicPayload::Projectile(projectile));
}

fn projectile_ref(world: &SimWorld, entnum: i32) -> Option<&ProjectileState> {
    match payload_by_number(world, entnum)? {
        DynamicPayload::Projectile(projectile) => Some(projectile),
        _ => None,
    }
}

fn script_mover_numbers_sorted(world: &SimWorld) -> Vec<i32> {
    kernel(world).occupied_numbers(|kind| {
        matches!(
            kind,
            EntityRunKind::ScriptMover | EntityRunKind::PrimaryLight
        )
    })
}

fn dropped_item_numbers_sorted(world: &SimWorld) -> Vec<i32> {
    world
        .payloads
        .items()
        .map(|item| item.state.number)
        .collect()
}

fn spawn_dropped_item(world: &mut SimWorld, item: DroppedItem) {
    if occupancy(world, item.state.number) != Some(EntityRunKind::Item) {
        panic!("dropped ET_ITEM has no Item think occupancy");
    }
    let number = item.state.number;
    bind_number(world, number, DynamicPayload::DroppedItem(item));
}

fn spawn_script_mover_row(world: &mut SimWorld, mover: ScriptMoverGentity) {
    if occupancy(world, mover.state.number) != Some(EntityRunKind::ScriptMover) {
        panic!("script mover has no ScriptMover think occupancy");
    }
    let number = mover.state.number;
    bind_number(world, number, DynamicPayload::ScriptMover(mover));
}

fn dropped_item_by_number(world: &SimWorld, number: i32) -> Option<DroppedItem> {
    match payload_by_number(world, number)? {
        DynamicPayload::DroppedItem(item) => Some(*item),
        _ => None,
    }
}

pub(crate) fn player_ref(world: &SimWorld, id: ClientId) -> Option<&PlayerState> {
    world
        .payloads
        .by_client
        .iter()
        .find(|(client, _)| *client == id)
        .map(|(_, state)| state)
}

fn spawn_script_mover(
    world: &mut SimWorld,
    id: ScriptModelId,
    origin: [f32; 3],
    angles: [f32; 3],
) -> Result<i32, crate::gentity::EntityAllocError> {
    if let Some(number) = world.gentity_number(id) {
        return Ok(number);
    }
    let entity = world.allocate_dynamic_entity(crate::gentity::EntityRunKind::ScriptMover)?;
    let number = entity.number();
    let state = crate::gentity::init_script_mover_state(number, origin, angles);
    let mover = ScriptMoverGentity {
        id,
        state,
        ..Default::default()
    };
    spawn_script_mover_row(world, mover);
    let content = world.content();
    if let Some(row) = world.collision_owner_mut(id) {
        crate::presence::follow_mover(row, &mover, state.tr_time, &content);
        if let Some(dobj) = &mut row.dobj
            && dobj.capability.is_some()
        {
            dobj.materialize();
        }
    }
    Ok(number)
}

fn begin_script_mover_rotate_velocity(
    world: &mut SimWorld,
    id: ScriptModelId,
    speed: [f32; 3],
    total_time_seconds: f32,
    level_time_ms: i32,
) -> bool {
    let Some(number) = world.gentity_number(id) else {
        return false;
    };
    let Some(mover) = world.script_mover_mut_by_number(number) else {
        return false;
    };
    crate::gentity::begin_script_mover_rotate_velocity(
        &mut mover.state,
        speed,
        total_time_seconds,
        level_time_ms,
    );
    true
}

fn begin_script_movers_rotate_velocity_supplied(
    world: &mut SimWorld,
    speed: f32,
    level_time_ms: i32,
) -> usize {
    let mut jobs = Vec::new();
    world.visit_script_movers(|mover| {
        let right = gamemode_iw4::fan_blade_right(mover.state.apos_tr_base);
        let delta = gamemode_iw4::fan_blade_rotate_delta(right, speed);
        jobs.push((mover.id, delta));
    });
    let mut n = 0;
    for (id, delta) in jobs {
        if world.begin_script_mover_rotate_velocity(
            id,
            delta,
            gamemode_iw4::FAN_BLADE_ROTATE_TIME,
            level_time_ms,
        ) {
            n += 1;
        }
    }
    n
}

pub(crate) fn validate_entity_payloads(world: &SimWorld) -> Result<(), String> {
    validate_payload_rows(
        world.state.entity_kernel(),
        world.state.retained_missile_events(),
        &world.payloads,
    )
}

fn validate_payload_rows(
    live_kernel: &crate::gentity::EntityKernel,
    events: &[entity_iw4::EntityState],
    payloads: &FlatPayloadRows,
) -> Result<(), String> {
    let kernel = live_kernel.to_snapshot();
    kernel
        .validate()
        .map_err(|error| format!("entity kernel: {error:?}"))?;
    for (index, slot) in kernel.slots.iter().enumerate() {
        let Some(occupied) = slot.occupied else {
            continue;
        };
        let number = crate::gentity::GENTITY_RESERVED_COUNT + index as i32;
        if occupied.transient_event_time_ms.is_some()
            && (occupied.kind != EntityRunKind::Missile
                || events.iter().filter(|event| event.number == number).count() != 1)
        {
            return Err(format!(
                "entity {number}: event hold lacks one terminal missile event"
            ));
        }
        let payload = payloads
            .by_number
            .get(number as usize)
            .and_then(Option::as_ref)
            .is_some_and(|payload| match occupied.kind {
                EntityRunKind::Missile => matches!(payload, DynamicPayload::Projectile(_)),
                EntityRunKind::Item => matches!(payload, DynamicPayload::DroppedItem(_)),
                EntityRunKind::ScriptMover => matches!(payload, DynamicPayload::ScriptMover(_)),
                _ => true,
            });
        if matches!(
            occupied.kind,
            EntityRunKind::Missile | EntityRunKind::Item | EntityRunKind::ScriptMover
        ) && payload == occupied.transient_event_time_ms.is_some()
        {
            return Err(format!(
                "entity {number}: expected payload or event hold, kind={:?}",
                occupied.kind
            ));
        }
    }
    for event in events {
        if event
            .number
            .checked_sub(crate::gentity::GENTITY_RESERVED_COUNT)
            .and_then(|index| usize::try_from(index).ok())
            .and_then(|index| kernel.slots.get(index))
            .and_then(|slot| slot.occupied)
            .is_none_or(|slot| {
                slot.kind != EntityRunKind::Missile || slot.transient_event_time_ms.is_none()
            })
        {
            return Err(format!(
                "terminal event {} has no missile hold",
                event.number
            ));
        }
    }
    for (index, payload) in payloads.by_number.iter().enumerate() {
        let Some(payload) = payload else { continue };
        let number = index as i32;
        let kind = kernel
            .occupied_kind(number)
            .ok_or_else(|| format!("payload {number} has no occupied slot"))?;
        let (expected, row_number) = payload.identity();
        if row_number != number {
            return Err(format!("index {number} points to payload {row_number}"));
        }
        if kind != expected {
            return Err(format!("payload {number}: {kind:?} != {expected:?}"));
        }
    }
    Ok(())
}
