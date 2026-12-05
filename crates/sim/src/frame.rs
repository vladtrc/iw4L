use core::ops::{Deref, DerefMut};

use playerstate_iw4::PlayerState;

use crate::carrier::SimWorld;
use crate::gentity::{EntityRunKind, ScriptMoverGentity};
use crate::identities::ScriptModelId;
use crate::item::DroppedItem;
use crate::snapshot::Snapshot;
use crate::world::{ClientId, SimState, Tick, blank_player_state};
use crate::{ClientLifecycle, ProjectileState};

#[derive(Clone, Copy, Debug)]
pub(crate) enum DynamicPayload {
    Projectile(ProjectileState),
    DroppedItem(DroppedItem),
    ScriptMover(ScriptMoverGentity),
}

#[derive(Debug, Default)]
pub(crate) struct PayloadStore {
    by_number: Vec<Option<DynamicPayload>>,
    by_client: Vec<(ClientId, PlayerState)>,
}

// Checkpoints retain typed payloads and rebuild this world's indexes against
// the restored kernel generations.
#[derive(Clone)]
pub(crate) struct FrameCheckpoint {
    state: SimState,
    players: Vec<(ClientId, PlayerState)>,
    projectiles: Vec<ProjectileState>,
    movers: Vec<ScriptMoverGentity>,
    items: Vec<DroppedItem>,
}

impl FrameCheckpoint {
    pub(crate) fn capture(world: &SimWorld) -> Result<Self, String> {
        validate_entity_payloads(world)?;
        Ok(Self {
            state: world.state.clone(),
            players: collect_players(world),
            projectiles: collect_projectiles(world),
            movers: collect_script_movers(world),
            items: collect_dropped_items(world),
        })
    }

    pub(crate) fn content(&self) -> std::sync::Arc<crate::SimContent> {
        self.state.content()
    }

    pub(crate) fn restore(&self, world: &mut SimWorld) {
        clear_payload_rows(world);
        world.state = self.state.clone();
        for &(client, state) in &self.players {
            spawn_player_row(world, client, state);
        }
        for &projectile in &self.projectiles {
            spawn_projectile(world, projectile);
        }
        for &mover in &self.movers {
            spawn_script_mover_row(world, mover);
        }
        for &item in &self.items {
            spawn_dropped_item(world, item);
        }
    }
}

pub struct FrameWorld<'w> {
    sim: &'w mut SimWorld,
}

impl<'w> FrameWorld<'w> {
    pub fn from_world(sim: &'w mut SimWorld) -> Self {
        Self { sim }
    }

    pub(crate) fn new(sim: &'w mut SimWorld) -> Self {
        Self { sim }
    }
}

impl Deref for FrameWorld<'_> {
    type Target = SimState;

    fn deref(&self) -> &Self::Target {
        &self.sim.state
    }
}

impl DerefMut for FrameWorld<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.sim.state
    }
}

impl FrameWorld<'_> {
    pub(crate) fn missile_collision_models(&self, id: crate::ProjectileId) -> Vec<ScriptModelId> {
        self.sim.round_script.missile_collision_models(id)
    }

    pub(crate) fn emit_script_entity_trace(&self) {
        if perf::enabled() {
            crate::script::host::trace::entities(
                &self.sim.round_script,
                self.entity_collision_capabilities(),
            );
        }
    }

    pub fn world_ref(&self) -> &SimWorld {
        self.sim
    }

    pub fn world(&mut self) -> &mut SimWorld {
        self.sim
    }

    pub(crate) fn projectile_by_number(&self, entnum: i32) -> Option<ProjectileState> {
        projectile_ref(self.sim, entnum).copied()
    }

    pub(crate) fn projectile_mut_by_number(&mut self, entnum: i32) -> Option<&mut ProjectileState> {
        match payload_mut_by_number(self.sim, entnum)? {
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
        let payload = take_payload_by_number(self.sim, number).expect("live entity payload");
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
            self.sim.round_script.retire_item_payload(number);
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
        validate_entity_payloads(self.sim)
    }

    pub(crate) fn push_projectile(&mut self, projectile: ProjectileState) {
        spawn_projectile(self.sim, projectile);
    }

    pub(crate) fn script_mover_mut_by_number(
        &mut self,
        number: i32,
    ) -> Option<&mut ScriptMoverGentity> {
        match payload_mut_by_number(self.sim, number)? {
            DynamicPayload::ScriptMover(mover) => Some(mover),
            _ => None,
        }
    }

    pub(crate) fn script_mover_by_number(&self, number: i32) -> Option<ScriptMoverGentity> {
        script_mover_by_number(self.sim, number)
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

    pub(crate) fn visit_script_movers(&self, visit: impl FnMut(&ScriptMoverGentity)) {
        visit_script_movers(self.sim, visit);
    }

    pub(crate) fn visit_projectiles(&self, visit: impl FnMut(&ProjectileState)) {
        visit_projectiles(self.sim, visit);
    }

    pub fn spawn_script_mover(
        &mut self,
        id: ScriptModelId,
        origin: [f32; 3],
        angles: [f32; 3],
    ) -> Result<i32, crate::EntityAllocError> {
        spawn_script_mover(self, id, origin, angles)
    }

    pub fn gentity_number(&self, id: ScriptModelId) -> Option<i32> {
        gentity_number(self.sim, id)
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

    pub fn set_script_mover_r_box(
        &mut self,
        number: i32,
        box_mid: [f32; 3],
        box_half: [f32; 3],
    ) -> bool {
        let Some(mover) = self.script_mover_mut_by_number(number) else {
            return false;
        };
        mover.box_mid = box_mid;
        mover.box_half = box_half;
        true
    }

    pub fn set_script_mover_origin(&mut self, number: i32, origin: [f32; 3]) -> bool {
        let Some(mover) = self.script_mover_mut_by_number(number) else {
            return false;
        };
        mover.state.tr_type = entity_iw4::TR_STATIONARY;
        mover.state.tr_delta = [0.0; 3];
        mover.state.tr_base = origin;
        true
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
        dropped_item_numbers_sorted(self.sim)
    }

    pub(crate) fn push_dropped_item(&mut self, item: DroppedItem) {
        spawn_dropped_item(self.sim, item);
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
        match payload_mut_by_number(self.sim, number)? {
            DynamicPayload::DroppedItem(item) => Some(item),
            _ => None,
        }
    }

    pub(crate) fn dropped_item_by_number(&self, number: i32) -> Option<DroppedItem> {
        dropped_item_by_number(self.sim, number)
    }

    pub(crate) fn ensure_player(&mut self, id: ClientId) -> &mut PlayerState {
        {
            let _ = self.client_meta_mut(id);
        }
        if player_ref(self.sim, id).is_none() {
            self.entity_kernel_mut().occupy_reserved(id.0 as i32);
            let mut ps = blank_player_state();

            ps.corpse_index = -1;
            spawn_player_row(self.sim, id, ps);
        }
        self.player_mut(id)
            .expect("ensure_player just inserted the row")
    }

    pub fn player(&self, id: ClientId) -> Option<&PlayerState> {
        player_ref(self.sim, id)
    }

    pub(crate) fn visit_players(&self, visit: impl FnMut(ClientId, &PlayerState)) {
        visit_players(self.sim, visit);
    }

    pub(crate) fn retire_client(&mut self, id: ClientId) {
        crate::script::disconnect_player(self.sim, id.0);
        self.deref_mut().forget_client_membership(id);
        unbind_client(self.sim, id);
    }

    pub(crate) fn player_mut(&mut self, id: ClientId) -> Option<&mut PlayerState> {
        self.sim
            .payloads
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
        self.deref_mut()
            .link_player_area(id, origin, bounds.mins, bounds.maxs)
    }

    pub(crate) fn link_player_standing_area(&mut self, id: ClientId) -> bool {
        let Some(origin) = self.player(id).map(|ps| ps.origin) else {
            return false;
        };
        self.deref_mut().link_player_area(
            id,
            origin,
            crate::bullet_collision::PLAYER_MINS,
            crate::bullet_collision::PLAYER_MAXS,
        )
    }

    pub(crate) fn unlink_player_area(&mut self, id: ClientId) -> bool {
        self.deref_mut().unlink_player_area(id)
    }

    pub(crate) fn for_each_player_mut(
        &mut self,
        mut visit: impl FnMut(ClientId, &mut PlayerState),
    ) {
        for (client, state) in &mut self.sim.payloads.by_client {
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

    pub fn set_legs_anim(&mut self, id: ClientId, legs_anim: i32) -> bool {
        let Some(ps) = self.player_mut(id) else {
            return false;
        };
        ps.legs_anim = legs_anim;
        true
    }

    pub fn set_viewangles(&mut self, id: ClientId, viewangles: [f32; 3]) -> bool {
        let Some(ps) = self.player_mut(id) else {
            return false;
        };
        ps.viewangles = viewangles;
        true
    }

    pub fn set_e_flags(&mut self, id: ClientId, e_flags: u32) -> bool {
        let Some(ps) = self.player_mut(id) else {
            return false;
        };
        ps.e_flags = e_flags;
        true
    }

    pub fn set_leanf(&mut self, id: ClientId, leanf: f32) -> bool {
        let Some(ps) = self.player_mut(id) else {
            return false;
        };
        ps.leanf = if ps.pm_flags & playerstate_iw4::pm_flags::SCRIPT_NO_LEAN != 0 {
            0.
        } else {
            leanf
        };
        true
    }

    pub fn set_view_height_target(&mut self, id: ClientId, view_height_target: i32) -> bool {
        let Some(ps) = self.player_mut(id) else {
            return false;
        };
        ps.view_height_target = view_height_target;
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
        SimState::alive_collision_poses(self, |id| player_ref(self.sim, id).copied())
    }

    pub(crate) fn current_sensor_trace(
        &self,
        query: crate::bullet_collision::BulletTraceQuery,
    ) -> crate::bullet_collision::TraceOutcome {
        let moved = self.player_poses_since_record(|id| player_ref(self.sim, id).copied());
        self.bullet_trace(query, moved.as_deref())
    }

    pub(crate) fn record_collision_history(&mut self, tick: Tick, msec: i32) {
        let ids = self.client_ids_sorted();
        let copies: Vec<(ClientId, PlayerState)> = ids
            .into_iter()
            .filter_map(|id| player_ref(self.sim, id).copied().map(|ps| (id, ps)))
            .collect();
        SimState::record_collision_history(self, tick, msec, |id| {
            copies
                .iter()
                .find(|(client, _)| *client == id)
                .map(|(_, ps)| *ps)
        });
    }

    pub fn lagcomp_query_for(
        &self,
        attacker: ClientId,
        current: Tick,
    ) -> crate::bullet_collision::LagcompQuery {
        SimState::lagcomp_query_for(self, attacker, current, |id| {
            player_ref(self.sim, id).copied()
        })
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

    pub fn snapshot(&self, tick: Tick) -> Snapshot {
        let mut snapshot = self.snapshot_with_dynamic_rows(
            tick,
            collect_players(self.sim),
            collect_projectiles(self.sim),
            collect_script_movers(self.sim),
            collect_dropped_items(self.sim),
            crate::script::host::audio::eq_disabled_entities(self.sim),
        );
        crate::script::host::model_state::publish(self.sim, &mut snapshot);
        snapshot.meta.campaign_dvars =
            crate::script::host::natives::iw4::campaign_shared_dvars(self.sim);
        snapshot
    }

    pub fn shutdown_game(&mut self) {
        *self.deref_mut() = SimState::new();
        clear_payload_rows(self.sim);
        self.sim.remote_missiles = None;
    }
}

pub(crate) fn collect_players(world: &SimWorld) -> Vec<(ClientId, PlayerState)> {
    world.payloads.by_client.clone()
}

pub(crate) fn collect_projectiles(world: &SimWorld) -> Vec<ProjectileState> {
    let mut rows = Vec::new();
    for entnum in projectile_numbers_sorted(world) {
        if let Some(projectile) = projectile_ref(world, entnum) {
            rows.push(*projectile);
        }
    }
    rows
}

pub(crate) fn collect_script_movers(world: &SimWorld) -> Vec<ScriptMoverGentity> {
    let mut rows = Vec::new();
    for number in script_mover_numbers_sorted(world) {
        if let Some(mover) = script_mover_by_number(world, number) {
            rows.push(mover);
        }
    }
    rows
}

pub(crate) fn collect_dropped_items(world: &SimWorld) -> Vec<DroppedItem> {
    let mut rows = Vec::new();
    for number in dropped_item_numbers_sorted(world) {
        if let Some(item) = dropped_item_by_number(world, number) {
            rows.push(item);
        }
    }
    rows
}

pub(crate) fn visit_players(world: &SimWorld, mut visit: impl FnMut(ClientId, &PlayerState)) {
    for (id, state) in &world.payloads.by_client {
        visit(*id, state);
    }
}

pub(crate) fn visit_projectiles(world: &SimWorld, mut visit: impl FnMut(&ProjectileState)) {
    for entnum in projectile_numbers_sorted(world) {
        if let Some(projectile) = projectile_ref(world, entnum) {
            visit(projectile);
        }
    }
}

pub(crate) fn visit_script_movers(world: &SimWorld, mut visit: impl FnMut(&ScriptMoverGentity)) {
    for number in script_mover_numbers_sorted(world) {
        if let Some(mover) = script_mover_by_number(world, number) {
            visit(&mover);
        }
    }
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

pub(crate) fn script_mover_by_id(world: &SimWorld, id: ScriptModelId) -> Option<ScriptMoverGentity> {
    for number in script_mover_numbers_sorted(world) {
        if let Some(mover) = script_mover_by_number(world, number)
            && mover.id == id
        {
            return Some(mover);
        }
    }
    None
}

pub(crate) fn clear_payload_rows(world: &mut SimWorld) {
    world.payloads = PayloadStore::default();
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

fn projectile_numbers_sorted(world: &SimWorld) -> Vec<i32> {
    kernel(world).occupied_numbers(|kind| kind == EntityRunKind::Missile)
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
    kernel(world)
        .occupied_numbers(|kind| kind == EntityRunKind::Item)
        .into_iter()
        .filter(|&number| dropped_item_by_number(world, number).is_some())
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

fn gentity_number(world: &SimWorld, id: ScriptModelId) -> Option<i32> {
    script_mover_by_id(world, id).map(|mover| mover.state.number)
}

fn spawn_script_mover(
    world: &mut FrameWorld<'_>,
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
    spawn_script_mover_row(world.sim, mover);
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
    world: &mut FrameWorld<'_>,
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
    world: &mut FrameWorld<'_>,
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

fn numbered_payload_numbers(world: &SimWorld) -> Vec<i32> {
    world
        .payloads
        .by_number
        .iter()
        .enumerate()
        .filter_map(|(number, payload)| payload.map(|_| number as i32))
        .collect()
}

pub(crate) fn validate_entity_payloads(world: &SimWorld) -> Result<(), String> {
    let live_kernel = kernel(world);
    let kernel = live_kernel.to_snapshot();
    kernel
        .validate()
        .map_err(|error| format!("entity kernel: {error:?}"))?;
    let events = world.state.retained_missile_events();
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
        let payload = payload_by_number(world, number).is_some_and(|payload| match occupied.kind {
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
    for number in numbered_payload_numbers(world) {
        let kind = kernel
            .occupied_kind(number)
            .ok_or_else(|| format!("payload {number} has no occupied slot"))?;
        let payload = payload_by_number(world, number).expect("numbered payload index");
        let (expected, row_number) = match payload {
            DynamicPayload::Projectile(row) => (EntityRunKind::Missile, row.entnum),
            DynamicPayload::DroppedItem(row) => (EntityRunKind::Item, row.state.number),
            DynamicPayload::ScriptMover(row) => (EntityRunKind::ScriptMover, row.state.number),
        };
        if row_number != number {
            return Err(format!("index {number} points to payload {row_number}"));
        }
        if kind != expected {
            return Err(format!("payload {number}: {kind:?} != {expected:?}"));
        }
    }
    Ok(())
}
