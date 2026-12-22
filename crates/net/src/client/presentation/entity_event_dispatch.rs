use entity_iw4::{
    EntityEventAction, EntityEventKind, UnsupportedEntityEvent, consume_entity_events,
    entity_event_action, packet_entity_uses_event_ring,
};
use frame::FrameState;
use sim::{EntityEventPayload, EventSequence, Tick};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::DispatchedEntityEvents;
use crate::NetState;
use crate::client::input::ClientActionInput;
use crate::client::presentation::entity_event_registry::{EntityEventDispatch, ev_dispatch_row};
use crate::client::presentation::projectiles::spawn_predicted_projectile;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EntityEventDomain {
    Snapshot,
    Ring,
    Predicted,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DispatchedEntityEvent {
    pub domain: EntityEventDomain,
    pub sequence: EventSequence,
    pub tick: Tick,
    pub event: EntityEventKind,
    pub payload: EntityEventPayload,
}

impl DispatchedEntityEvent {
    pub fn bullet_impact(&self) -> sim::PelletFxRecord {
        let payload = self.payload;
        sim::PelletFxRecord {
            attacker: payload.attacker_entity_num,
            weapon: payload.weapon,
            correlation: payload.correlation,
            fire_cause: payload.fire_cause,
            pellet: payload.pellet,
            segment: payload.segment,
            hand: payload.hand,
            start: payload.origin2,
            end: payload.origin,
            normal: payload.direction,
            surf_type: payload.surf_type,
            surface_flags: payload.surface_flags,
            flesh_flags: payload.event_parm as u8,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityRumble {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityEventSound {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityWeaponFire {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug)]
pub struct WeaponFirePing {
    pub number: i32,
    pub origin_xy: [f32; 2],
}

#[derive(Default, Debug)]
pub struct WeaponFirePingBus {
    pub pings: Vec<WeaponFirePing>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityEjectBrass {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityBulletHit {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityGrenadeContact {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityExplosion {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityPhysicsSphere {
    pub entity: crate::CEntityId,
    pub origin: [f32; 3],
    pub outer_radius: f32,
    pub inner_radius: f32,
    pub magnitude: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityPlayFx {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityObituary {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
    pub in_killcam: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityMovementSound {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityMeleeBlood {
    pub entity: crate::CEntityId,
    pub event: DispatchedEntityEvent,
}

const TARGET_RETRY_CAPACITY: usize = 8192;
const TARGET_RETRY_WORK: usize = 256;
const TARGET_RETRY_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug)]
struct DeferredTarget {
    client: sim::ClientId,
    life: sim::LifeSequence,
    deadline: Instant,
}

#[derive(Debug)]
struct DeferredEntityEvent {
    record: sim::EntityEventRecord,
    target: DeferredTarget,
}

#[derive(Debug, Default)]
pub struct EntityEventCursor {
    seen_through: u32,

    archived_through: Option<(EventSequence, Tick)>,
    start_tick: Option<Tick>,
    predicted_shots: u32,
    deferred: VecDeque<DeferredEntityEvent>,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppliedEntityEventWalk {
    pub walked: u32,
    pub dispatched: u32,
    pub local_fire: u32,
    pub seen_through: u32,

    pub occupancy_fired: u32,

    pub last_event: i32,

    pub last_number: i32,
}

#[derive(Default, Debug)]
pub struct UnsupportedEntityEvents {
    pub total: u32,

    pub first: Option<EntityEventKind>,
    warned: bool,
}

impl UnsupportedEntityEvents {
    fn note(&mut self, event: EntityEventKind) {
        self.total = self.total.saturating_add(1);
        if self.first.is_none() {
            self.first = Some(event);
        }
        if !self.warned {
            self.warned = true;

            let (name, why) = match ev_dispatch_row(event) {
                Some(row) => (
                    row.name,
                    match row.dispatch {
                        EntityEventDispatch::Unsupported(reason) => reason,
                        EntityEventDispatch::Observer(_) | EntityEventDispatch::OwnerInput => {
                            "declared as classified in EV_DISPATCH_REGISTRY, yet the classifier \
                             rejected it — G-BUS-1 should have caught this"
                        }
                    },
                ),
                None => (
                    "unmodelled",
                    "not in entity_iw4::EntityEventKind::TAXONOMY: a table slot this build \
                     does not model at all",
                ),
            };
            diag::warn!(
                Net,
                "entity events: {} (#{:#x}) has no client handler — {} \
                 (further unsupported events counted, not printed)",
                name,
                event.0,
                why
            );
        }
    }
}

impl EntityEventCursor {
    pub fn accepts(&mut self, record: &sim::EntityEventRecord, local: sim::ClientId) -> bool {
        if !record.audience.projects_to(local) {
            return false;
        }
        if !record
            .sequence
            .is_newer_than(EventSequence(self.seen_through))
        {
            return false;
        }
        self.seen_through = record.sequence.0;
        true
    }

    pub fn accepts_archived(
        &mut self,
        record: &sim::EntityEventRecord,
        local: sim::ClientId,
    ) -> bool {
        if !record.audience.projects_to(local) {
            return false;
        }
        if let Some((sequence, _)) = self.archived_through
            && !record.sequence.is_newer_than(sequence)
        {
            return false;
        }
        self.archived_through = Some((record.sequence, record.tick));
        true
    }

    pub const fn seen_through(&self) -> EventSequence {
        EventSequence(self.seen_through)
    }
}

pub(crate) fn dispatch_entity_events(frame: &FrameState, net: &mut NetState) {
    // Replay never predicts, so the recorded owner fire is the only one.
    let owner_predicted = frame.role != frame::RuntimeRole::Replay;
    net.applied_entity_event_walk.walked = 0;
    net.applied_entity_event_walk.dispatched = 0;
    net.applied_entity_event_walk.local_fire = 0;
    net.applied_entity_event_walk.occupancy_fired = 0;
    net.applied_entity_event_walk.last_event = 0;
    net.applied_entity_event_walk.last_number = 0;
    net.applied_entity_event_walk.seen_through = net.entity_event_cursor.seen_through;
    if !net.last_adopted.applied_this_frame && net.entity_event_cursor.deferred.is_empty() {
        return;
    }
    let local = net.local_present_client.0;
    let tick = net
        .last_adopted
        .next()
        .map(|snapshot| snapshot.view_tick(local))
        .unwrap_or(Tick(0));
    let local_number = i32::try_from(local.0).unwrap_or(-1);
    if net.entity_event_cursor.start_tick.is_none() {
        net.entity_event_cursor.start_tick = net
            .last_adopted
            .next()
            .map(|snapshot| snapshot.view_tick(local));
    }
    let in_killcam = net.pending_presented_entity_events.in_killcam;
    for entry in net.centity_slots.iter_entries_mut() {
        let entity = entry.id;
        let identity = &entry.identity;
        let runtime = &mut entry.runtime;
        if !packet_entity_uses_event_ring(runtime.next_state.e_type) {
            continue;
        }

        let next_state = runtime.next_state;
        let origin = runtime.origin;
        let mut cursor = runtime.previous_event_sequence;
        consume_entity_events(&next_state, &mut cursor, |ev| {
            net.applied_entity_event_walk.occupancy_fired = net
                .applied_entity_event_walk
                .occupancy_fired
                .saturating_add(1);
            let number = i32::from(identity.number());
            EventView {
                local_number,
                in_killcam,
                owner_predicted,
            }
            .dispatch(
                &mut net.dispatched_events,
                &mut net.action_input,
                number,
                entity,
                DispatchedEntityEvent {
                    domain: EntityEventDomain::Ring,
                    sequence: EventSequence(u32::try_from(ev.sequence).unwrap_or(0)),
                    tick,
                    event: ev.event,
                    payload: EntityEventPayload {
                        number,
                        other_entity_num: next_state.other_entity_num,
                        attacker_entity_num: next_state.attacker_entity_num,
                        event_parm: ev.event_parm,
                        origin,
                        surf_type: (ev.event_parm & 0x1f) as u8,
                        weapon: u32::try_from(next_state.index).unwrap_or(0),
                        ..Default::default()
                    },
                },
                &mut net.applied_entity_event_walk,
                &mut net.unsupported_entity_events,
            );
        });
        runtime.previous_event_sequence = cursor;
    }
    let count = net
        .entity_event_cursor
        .deferred
        .len()
        .min(TARGET_RETRY_WORK);
    let remaining = net.entity_event_cursor.deferred.split_off(count);
    let retry = std::mem::replace(&mut net.entity_event_cursor.deferred, remaining);
    let records = retry
        .into_iter()
        .map(|retry| (false, retry.record, Some(retry.target)))
        .chain(
            net.pending_presented_entity_events
                .live
                .drain(..)
                .map(|record| (false, record, None)),
        )
        .chain(
            net.pending_presented_entity_events
                .archived
                .drain(..)
                .map(|record| (true, record, None)),
        );
    let now = Instant::now();
    for (archived, record, retry) in records {
        if archived != in_killcam
            || net
                .entity_event_cursor
                .start_tick
                .is_some_and(|start| record.tick.0 < start.0)
        {
            continue;
        }
        net.applied_entity_event_walk.walked =
            net.applied_entity_event_walk.walked.saturating_add(1);
        if let Some(target) = retry {
            if !record.audience.projects_to(local) {
                continue;
            }
            let number = record.payload.number;
            if now >= target.deadline {
                diag::warn_once!(
                    Net,
                    "event {sequence} for entity {number} expired while waiting for its target",
                    sequence = (record.sequence).0
                );
                continue;
            }
            let life = net
                .last_adopted
                .next()
                .and_then(|snapshot| snapshot.meta.for_client(target.client))
                .map(|meta| meta.life_sequence);
            if life != Some(target.life) {
                diag::warn_once!(
                    Net,
                    "event for entity {number} requires life {expected}, current life is {current:?}",
                    expected = (target.life).0,
                    current = life
                );
                continue;
            }
        }
        let accepted = if retry.is_some() {
            true
        } else if archived {
            net.entity_event_cursor.accepts_archived(&record, local)
        } else {
            net.entity_event_cursor.accepts(&record, local)
        };
        if !accepted {
            continue;
        }
        net.applied_entity_event_walk.last_event = record.event.0;
        net.applied_entity_event_walk.last_number = record.payload.number;

        let dispatched = DispatchedEntityEvent {
            domain: EntityEventDomain::Snapshot,
            sequence: record.sequence,
            tick: record.tick,
            event: record.event,
            payload: record.payload,
        };
        let number = record.payload.number;
        if !archived
            && let Some(cause) = record.payload.fire_cause
            && i32::try_from(cause.client.0).ok() == Some(number)
        {
            let life = net
                .last_adopted
                .next()
                .and_then(|snapshot| snapshot.meta.for_client(cause.client))
                .map(|meta| meta.life_sequence);
            if life.is_some_and(|life| life != cause.life) {
                diag::warn_once!(
                    Net,
                    "event for entity {number} requires life {expected}, current life is {current:?}",
                    expected = (cause.life).0,
                    current = life
                );
                continue;
            }
        }
        let resolved = match u16::try_from(number) {
            Ok(number) => net.centity_slots.entity_for_number(number),
            Err(_) => {
                diag::warn_once!(Net, "entity number {number} is not a u16 entity number");
                continue;
            }
        };

        let entity = match super::entity_event_recipient::recipient(record.event, resolved) {
            Some(entity) => entity,
            None => {
                diag::warn_once!(Net, "entity number {number} has no live entity");
                if !archived {
                    let target = retry.or_else(|| {
                        let client = sim::ClientId(u32::try_from(number).ok()?);
                        let life = net
                            .last_adopted
                            .next()?
                            .meta
                            .for_client(client)?
                            .life_sequence;
                        Some(DeferredTarget {
                            client,
                            life,
                            deadline: now + TARGET_RETRY_WAIT,
                        })
                    });
                    if let Some(target) = target {
                        if net.entity_event_cursor.deferred.len() == TARGET_RETRY_CAPACITY {
                            diag::warn_once!(
                                Net,
                                "event {sequence} for entity {number} exceeded the target retry budget",
                                sequence = (record.sequence).0
                            );
                        } else {
                            net.entity_event_cursor
                                .deferred
                                .push_back(DeferredEntityEvent { record, target });
                        }
                    }
                }
                continue;
            }
        };
        // A predicted muzzle impact may suppress the owner's visual event.
        // Only the accepted snapshot segment should damage dynamic props.
        if entity_event_action(record.event) == Ok(EntityEventAction::BulletHit) {
            net.pending_accepted_impacts
                .push_bullet(record.tick, dispatched.bullet_impact());
        }
        EventView {
            local_number,
            in_killcam: archived,
            owner_predicted,
        }
        .dispatch(
            &mut net.dispatched_events,
            &mut net.action_input,
            number,
            entity,
            dispatched,
            &mut net.applied_entity_event_walk,
            &mut net.unsupported_entity_events,
        );
    }
    net.applied_entity_event_walk.seen_through = net.entity_event_cursor.seen_through;
}

pub(crate) fn dispatch_owner_events(frame: &FrameState, net: &mut NetState) {
    if frame.lifecycle.timeline == Some(frame::Timeline::Killcam) {
        net.client_prediction.get_mut().0.take_actions();
        return;
    }
    let local = net.local_present_client.0;
    let local_number = local.0 as i32;
    let Some(entity) = u16::try_from(local_number)
        .ok()
        .and_then(|number| net.centity_slots.entity_for_number(number))
    else {
        return;
    };
    let (life, roundtrip, actions) = {
        let pred = &mut net.client_prediction.get_mut().0;
        (pred.local_life(), pred.roundtrip(), pred.take_actions())
    };
    let mut launches = Vec::new();
    let mut emit = |tick: sim::Tick, event: EntityEventKind, payload: sim::EntityEventPayload| {
        if entity_event_action(event) == Ok(EntityEventAction::WeaponFire) {
            net.entity_event_cursor.predicted_shots =
                net.entity_event_cursor.predicted_shots.wrapping_add(1);
            perf::instant!("owner_shot", "iw4l.sim", |ctx| {
                ctx.arg("source", "predicted");
                ctx.arg(
                    "ordinal",
                    i64::from(net.entity_event_cursor.predicted_shots),
                );
                ctx.arg("tick", i64::from(tick.0));
            });
        }
        let sequence = net.client_prediction.get_mut().0.next_owner_event();
        EventView {
            local_number,
            in_killcam: false,
            owner_predicted: true,
        }
        .dispatch(
            &mut net.dispatched_events,
            &mut net.action_input,
            local_number,
            entity,
            DispatchedEntityEvent {
                domain: EntityEventDomain::Predicted,
                sequence,
                tick,
                event,
                payload,
            },
            &mut net.applied_entity_event_walk,
            &mut net.unsupported_entity_events,
        );
    };
    for (tick, action) in actions {
        match action {
            weapon_iw4::WeaponAction::Fire(fire) => {
                if fire.cause.is_some_and(|cause| Some(cause.life) != life) {
                    continue;
                }
                perf::instant!("predicted_weapon_fire", "iw4l.sim", |ctx| {
                    ctx.arg("client", i64::from(local.0));
                    if let Some(cause) = fire.cause {
                        ctx.arg("life", i64::from(cause.life.0));
                        ctx.arg("command", i64::from(cause.command.0));
                        ctx.arg("ordinal", i64::from(cause.ordinal));
                        ctx.arg("hand", i64::from(cause.hand));
                    }
                });
                emit(
                    tick,
                    entity_iw4::predicted_weapon_fire_event(fire.hand as i32, fire.last_shot),
                    sim::EntityEventPayload {
                        number: local_number,
                        weapon: fire.weapon,
                        correlation: fire.shot_id.0,
                        fire_cause: fire.cause,
                        hand: fire.hand,
                        origin: fire.origin,
                        direction: fire.angles,
                        ..Default::default()
                    },
                );
                if let Some(snapshot) = net.last_adopted.next() {
                    let effects = sim::owner_shot_effects(
                        &net.client_collision.0,
                        snapshot,
                        tick,
                        local,
                        &fire,
                    );
                    for (event, payload) in effects.events {
                        emit(tick, event, payload);
                    }
                    net.pending_pellet_fx.0.extend(effects.pellets);
                }
                if let (Some(cause), Some(combat_seed)) = (fire.cause, fire.combat_seed)
                    && let Some(launch) =
                        sim::shot_launch_motion(&net.client_level.content, tick, &fire, combat_seed)
                {
                    launches.push((cause, fire.weapon, tick, launch));
                }
            }
            weapon_iw4::WeaponAction::OffhandUsed {
                weapon,
                remaining_fuse_ms,
                cause: Some(cause),
                combat_seed: Some(combat_seed),
                origin,
                angles,
                velocity,
            } => {
                if Some(cause.life) != life {
                    continue;
                }
                let Some(facts) = net.client_level.content.equipment_facts_for(weapon) else {
                    continue;
                };
                let launch = sim::ProjectileLaunch {
                    tick,
                    origin,
                    angles,
                    owner_velocity: velocity,
                    combat_seed,
                }
                .grenade_motion(&facts, sim::GrenadeLaunchKind::Thrown { remaining_fuse_ms });
                launches.push((cause, weapon, tick, launch));
            }
            weapon_iw4::WeaponAction::Brass {
                weapon,
                hand,
                pending,
                origin,
            } => {
                if pending.is_some_and(|pending| Some(pending.life) != life) {
                    continue;
                }
                emit(
                    tick,
                    if hand == 1 {
                        EntityEventKind::EJECT_BRASS_LEFT
                    } else {
                        EntityEventKind::EJECT_BRASS
                    },
                    sim::EntityEventPayload {
                        number: local_number,
                        weapon,
                        hand,
                        origin,
                        correlation: pending.map_or(0, |pending| pending.shot.0),
                        fire_cause: pending.and_then(|pending| pending.cause),
                        ..Default::default()
                    },
                );
            }
            _ => {}
        }
    }
    for (cause, weapon, tick, launch) in launches {
        spawn_predicted_projectile(
            &mut net.centity_slots,
            cause,
            weapon,
            tick,
            launch,
            roundtrip,
        );
    }
}

#[derive(Clone, Copy)]
struct EventView {
    local_number: i32,
    in_killcam: bool,
    owner_predicted: bool,
}

impl EventView {
    #[allow(clippy::too_many_arguments)]
    fn dispatch(
        self,
        out: &mut DispatchedEntityEvents,
        action_input: &mut ClientActionInput,
        number: i32,
        entity: crate::CEntityId,
        dispatched: DispatchedEntityEvent,
        walk: &mut AppliedEntityEventWalk,
        unsupported: &mut UnsupportedEntityEvents,
    ) {
        let Self {
            local_number,
            in_killcam,
            owner_predicted,
        } = self;
        let action = entity_event_action(dispatched.event);
        let owner_replica = owner_predicted
            && !in_killcam
            && dispatched.domain != EntityEventDomain::Predicted
            && number == local_number;
        let world_hit = !(0..playerstate_iw4::PLAYER_CORPSE_ENTITY_BASE)
            .contains(&dispatched.payload.other_entity_num);
        if owner_replica
            && (matches!(
                action,
                Ok(EntityEventAction::WeaponFire | EntityEventAction::EjectBrass)
            ) || action == Ok(EntityEventAction::BulletHit) && world_hit)
        {
            return;
        }
        if matches!(
            action,
            Ok(EntityEventAction::WeaponFire
                | EntityEventAction::EjectBrass
                | EntityEventAction::BulletHit)
        ) {
            perf::instant!("weapon_fx_event", "iw4l.sim", |ctx| {
                ctx.arg("entity", entity.to_bits());
                ctx.arg("number", i64::from(number));
                ctx.arg("local", i64::from(local_number));
                ctx.arg("archived", in_killcam);
                ctx.arg("sequence", i64::from(dispatched.sequence.0));
                ctx.arg("tick", i64::from(dispatched.tick.0));
                ctx.arg(
                    "domain",
                    match dispatched.domain {
                        EntityEventDomain::Predicted => "predicted",
                        EntityEventDomain::Snapshot => "snapshot",
                        EntityEventDomain::Ring => "ring",
                    },
                );
                ctx.arg(
                    "kind",
                    match action {
                        Ok(EntityEventAction::WeaponFire) => "fire",
                        Ok(EntityEventAction::EjectBrass) => "brass",
                        _ => "hit",
                    },
                );
                ctx.arg("world_hit", world_hit);
            });
        }
        let mut did = false;
        match entity_event_action(dispatched.event) {
            Ok(EntityEventAction::None | EntityEventAction::OwnerStance) => {}
            Ok(EntityEventAction::Sound) => {
                did = true;
                out.event_sounds.push(EntityEventSound {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::WeaponFire) => {
                did = true;
                if number == local_number {
                    walk.local_fire = walk.local_fire.saturating_add(1);
                }
                out.weapon_fires.push(EntityWeaponFire {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::EjectBrass) => {
                did = true;
                out.eject_brass.push(EntityEjectBrass {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::BulletHit) => {
                did = true;
                out.bullet_hits.push(EntityBulletHit {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::GrenadeContact) => {
                did = true;
                out.grenade_contacts.push(EntityGrenadeContact {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::Explosion) => {
                did = true;
                out.explosions.push(EntityExplosion {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::Rumble) => {
                did = true;
                out.rumbles.push(EntityRumble {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::PhysicsSphere) => {
                did = true;
                let [outer_radius, inner_radius, magnitude] = dispatched.payload.origin2;
                out.physics_spheres.push(EntityPhysicsSphere {
                    entity,
                    origin: dispatched.payload.origin,
                    outer_radius,
                    inner_radius,
                    magnitude,
                });
            }
            Ok(EntityEventAction::PlayFx) => {
                did = true;
                out.play_fx.push(EntityPlayFx {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::Obituary) => {
                did = true;
                out.obituaries.push(EntityObituary {
                    entity,
                    event: dispatched,
                    in_killcam,
                });
            }
            Ok(EntityEventAction::MovementSound) => {
                did = true;
                out.movement_sounds.push(EntityMovementSound {
                    entity,
                    event: dispatched,
                });
            }
            Ok(EntityEventAction::ResetAds) => {
                did = true;
                if dispatched.payload.number == local_number {
                    input_iw4::set_ads(&mut action_input.client, false);
                }
            }
            Ok(EntityEventAction::MeleeBlood) => {
                did = true;
                out.melee_bloods.push(EntityMeleeBlood {
                    entity,
                    event: dispatched,
                });
            }
            Err(UnsupportedEntityEvent(event)) => {
                did = true;
                unsupported.note(event);
            }
        }
        if did {
            walk.dispatched = walk.dispatched.saturating_add(1);
        }
    }
}
