use frame::pose::LocalPose;
use frame::ScopeApp;
use render_scene::camera_state::SceneVisibility;
use std::collections::HashMap;
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use glam::prelude::*;
use entity_iw4::EntityEventKind;

use crate::adapters::anim::dyn_ent::xmodel_radius;
use crate::adapters::anim::dyn_ent_phys::{DynEntPhysImpulse, DynEntPhysWorld};
use crate::adapters::fx::present::{FxElemInfoCache, play_named_oriented_in_world};
use crate::adapters::fx::world_mark::FrontendFxScene;
use crate::prepare::scene::cull::DynEntModelEntity;
use crate::prepare::scene::world::{WorldDynEntInstance, WorldScene};
use assets::{BoundWeapons, PreparedWeapons};
use net::{ClientPredictionState, EntityEventSound, EntityExplosion, EntityPhysicsSphere};
use render_fx::{EntityMarks, HostFxSystem, PreparedFxCatalog};

type WakeCellBoundsOutput = Option<((i32, i32, i32), (i32, i32, i32))>;

pub const DYNENT_BULLET_FORCE: f32 = 1000.0;

pub const DYNENT_EXPLODE_FORCE: f32 = 12500.0;

pub const DYNENT_EXPLODE_UPBIAS: f32 = 0.5;

pub const DYNENT_EXPLODE_MIN_FORCE: f32 = 40.0;

pub const DYNENT_EXPLODING_BULLET_FORCE: f32 = 3500.0;

pub const DYNENT_EXPLODING_BULLET_MIN_FORCE: f32 = 5.0;

const PLAYER_MINS: Vec3 = Vec3::new(-15.0, -15.0, 0.0);
const PLAYER_MAXS: Vec3 = Vec3::new(15.0, 15.0, 70.0);

const PLAYER_WAKE_SPEED: f32 = 12.0;

#[derive(Resource, Debug, Default)]
pub struct DynEntWakeBroadphase {
    entries: Vec<DynEntWakeEntry>,
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
    marks: Vec<u32>,
    candidate_indices: Vec<usize>,
    candidates: Vec<Entity>,
    generation: u32,
    built: bool,
    pub entry_n: u32,
    pub cell_n: u32,
    pub query_n: u32,
    pub candidate_n: u32,
    pub full_scan_n: u32,
    pub fallback_n: u32,
    pub query_ms: f32,
}

#[derive(Clone, Copy, Debug)]
struct DynEntWakeEntry {
    entity: Entity,
    center: Vec3,
    radius: f32,
}

const DYNENT_WAKE_CELL_SIZE: f32 = 256.0;

const DYNENT_WAKE_MAX_QUERY_CELLS: i64 = 4096;

fn wake_cell(v: f32) -> Option<i32> {
    v.is_finite()
        .then(|| (v / DYNENT_WAKE_CELL_SIZE).floor() as i32)
}

fn wake_cell_bounds(mins: Vec3, maxs: Vec3) -> WakeCellBoundsOutput {
    if !mins.is_finite() || !maxs.is_finite() {
        return None;
    }
    Some((
        (wake_cell(mins.x)?, wake_cell(mins.y)?, wake_cell(mins.z)?),
        (wake_cell(maxs.x)?, wake_cell(maxs.y)?, wake_cell(maxs.z)?),
    ))
}

fn wake_query_cell_n(lo: (i32, i32, i32), hi: (i32, i32, i32)) -> i64 {
    let dx = i64::from(hi.0) - i64::from(lo.0) + 1;
    let dy = i64::from(hi.1) - i64::from(lo.1) + 1;
    let dz = i64::from(hi.2) - i64::from(lo.2) + 1;
    dx.max(0)
        .saturating_mul(dy.max(0))
        .saturating_mul(dz.max(0))
}

impl DynEntWakeBroadphase {
    fn rebuild(&mut self, entries: impl IntoIterator<Item = DynEntWakeEntry>) {
        self.entries.clear();
        self.cells.clear();
        self.candidate_indices.clear();
        self.candidates.clear();
        self.query_n = 0;
        self.candidate_n = 0;
        self.full_scan_n = 0;
        self.fallback_n = 0;
        self.query_ms = 0.0;
        self.built = true;

        for entry in entries {
            let index = self.entries.len();
            self.entries.push(entry);
            let radius = Vec3::splat(entry.radius.max(0.0));
            let Some((lo, hi)) = wake_cell_bounds(entry.center - radius, entry.center + radius)
            else {
                self.built = false;
                continue;
            };
            for z in lo.2..=hi.2 {
                for y in lo.1..=hi.1 {
                    for x in lo.0..=hi.0 {
                        self.cells.entry((x, y, z)).or_default().push(index);
                    }
                }
            }
        }
        self.marks.resize(self.entries.len(), 0);
        self.marks.fill(0);
        self.generation = 0;
        self.entry_n = self.entries.len() as u32;
        self.cell_n = self.cells.len() as u32;
    }

    fn query_aabb(&mut self, mins: Vec3, maxs: Vec3) -> Option<&[Entity]> {
        self.query_n = self.query_n.saturating_add(1);
        self.full_scan_n = self.full_scan_n.saturating_add(self.entries.len() as u32);
        let Some((lo, hi)) = wake_cell_bounds(mins, maxs) else {
            self.fallback_n = self.fallback_n.saturating_add(1);
            return None;
        };
        if !self.built || wake_query_cell_n(lo, hi) > DYNENT_WAKE_MAX_QUERY_CELLS {
            self.fallback_n = self.fallback_n.saturating_add(1);
            return None;
        }

        self.generation = self.generation.wrapping_add(1);
        if self.generation == 0 {
            self.marks.fill(0);
            self.generation = 1;
        }
        self.candidate_indices.clear();
        for z in lo.2..=hi.2 {
            for y in lo.1..=hi.1 {
                for x in lo.0..=hi.0 {
                    let Some(indices) = self.cells.get(&(x, y, z)) else {
                        continue;
                    };
                    for &index in indices {
                        if self.marks[index] == self.generation {
                            continue;
                        }
                        self.marks[index] = self.generation;
                        self.candidate_indices.push(index);
                    }
                }
            }
        }
        self.candidate_indices.sort_unstable();
        self.candidates.clear();
        self.candidates.extend(
            self.candidate_indices
                .iter()
                .map(|&index| self.entries[index].entity),
        );
        self.candidate_n = self
            .candidate_n
            .saturating_add(self.candidates.len() as u32);
        Some(&self.candidates)
    }

    fn segment_candidates(&mut self, start: Vec3, end: Vec3) -> Option<&[Entity]> {
        self.query_aabb(start.min(end), start.max(end))
    }

    fn sphere_candidates(&mut self, center: Vec3, radius: f32) -> Option<&[Entity]> {
        let extent = Vec3::splat(radius.max(0.0));
        self.query_aabb(center - extent, center + extent)
    }
}

pub(crate) fn rebuild_dyn_ent_wake_broadphase(
    catalog: Option<Res<frame::FrameValue<assets::PreparedSceneModels>>>,
    instances: Query<(Entity, &WorldDynEntInstance, &LocalPose), With<DynEntModelEntity>>,
    mut broadphase: ResMut<DynEntWakeBroadphase>,
) {
    let catalog = catalog.as_deref().map(|prepared| &prepared.0);
    broadphase.rebuild(instances.iter().map(|(entity, inst, transform)| {
        let radius = can_wake(inst)
            .map(|_| xmodel_radius(catalog, &inst.current_model).max(1.0))
            .unwrap_or(0.0);
        DynEntWakeEntry {
            entity,
            center: transform.translation,
            radius,
        }
    }));
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct ExplosionDvars {
    force: f32,
    upbias: f32,
    min_force: f32,
}

const GRENADE_EXPLODE_DVARS: ExplosionDvars = ExplosionDvars {
    force: DYNENT_EXPLODE_FORCE,
    upbias: DYNENT_EXPLODE_UPBIAS,
    min_force: DYNENT_EXPLODE_MIN_FORCE,
};

const EXPLODING_BULLET_DVARS: ExplosionDvars = ExplosionDvars {
    force: DYNENT_EXPLODING_BULLET_FORCE,
    upbias: DYNENT_EXPLODE_UPBIAS,
    min_force: DYNENT_EXPLODING_BULLET_MIN_FORCE,
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct ExplosionFalloff {
    inner_radius: f32,
    outer_radius: f32,
    magnitude: f32,
}

impl ExplosionFalloff {
    fn at_distance(self, dist: f32) -> Option<f32> {
        let Self {
            inner_radius,
            outer_radius,
            magnitude: in_scale,
        } = self;
        if outer_radius <= 0.0 || dist >= outer_radius {
            return None;
        }
        let mut scale = in_scale;
        if dist > inner_radius && inner_radius < outer_radius {
            scale *= (dist - outer_radius) / (inner_radius - outer_radius);
            if scale < 0.0 {
                scale = 0.0;
            }
        }
        Some(scale)
    }
}

pub(crate) fn explosion_damage(inner_damage: i32, outer_damage: i32, scale: f32) -> i32 {
    ((inner_damage - outer_damage) as f32 * scale + outer_damage as f32) as i32
}

pub(crate) fn apply_health(health: &mut i32, damage: i32) -> bool {
    if damage <= 0 || *health <= 0 {
        return false;
    }
    *health -= damage;
    if *health <= 0 {
        *health = 0;
        true
    } else {
        false
    }
}

fn is_destroyable(ty: asset_world::DynEntType) -> bool {
    asset_world::dyn_ent_props(ty).is_some_and(|props| props.destroyable)
}

pub(crate) fn explosion_impulse(
    origin: Vec3,
    pose: Vec3,
    falloff: ExplosionFalloff,
    explosive_scale: f32,
    explicit: Vec3,
    cylinder: bool,
    dvars: ExplosionDvars,
) -> Option<Vec3> {
    if !origin.is_finite() || !pose.is_finite() {
        return None;
    }
    let dist = pose.distance(origin);
    let scale = falloff.at_distance(dist)?;
    let force = scale * explosive_scale * dvars.force;
    if !force.is_finite() {
        return None;
    }
    let dir = if explicit.length_squared() > 0.0 {
        explicit
    } else {
        if force < dvars.min_force {
            return None;
        }
        let mut diff = pose - origin;
        if cylinder {
            diff.z = 0.0;
        }
        let mut n = diff.try_normalize().unwrap_or(Vec3::Z);
        n.z += dvars.upbias;
        n.try_normalize()?
    };
    if force <= 0.0 {
        return None;
    }
    Some(dir * force)
}

pub(crate) fn bullet_impulse(hit_dir: Vec3, bullet_scale: f32) -> Option<Vec3> {
    let dir = hit_dir.try_normalize()?;
    Some(dir * DYNENT_BULLET_FORCE * bullet_scale)
}

fn closest_t_on_segment(start: Vec3, end: Vec3, point: Vec3) -> f32 {
    let d = end - start;
    let len2 = d.length_squared();
    if len2 < 1e-12 {
        return 0.0;
    }
    ((point - start).dot(d) / len2).clamp(0.0, 1.0)
}

pub(crate) fn segment_hits_sphere(
    start: Vec3,
    end: Vec3,
    center: Vec3,
    radius: f32,
) -> Option<f32> {
    let t = closest_t_on_segment(start, end, center);
    let p = start + (end - start) * t;
    if p.distance_squared(center) <= radius * radius {
        Some(t)
    } else {
        None
    }
}

fn aabb_sphere_overlap(mins: Vec3, maxs: Vec3, center: Vec3, radius: f32) -> bool {
    let q = center.clamp(mins, maxs);
    q.distance_squared(center) <= radius * radius
}

fn can_wake(inst: &WorldDynEntInstance) -> Option<&asset_world::OwnedPhysPreset> {
    if inst.dead {
        return None;
    }
    let props = asset_world::dyn_ent_props(inst.ty)?;
    if !props.use_physics {
        return None;
    }
    let preset = inst.phys_preset.as_ref()?;
    if preset.mass <= 0.0 {
        return None;
    }
    Some(preset)
}

fn weapon_radii(weapons: Option<&BoundWeapons<'_>>, weapon: u32) -> Option<(f32, f32)> {
    let facts = weapons?.row(weapon)?.event_facts()?;
    let outer = facts.explosion_radius.max(0) as f32;
    if outer <= 0.0 {
        return None;
    }
    let inner = (facts.explosion_radius_min.max(0) as f32).min(outer);
    Some((inner, outer))
}

fn weapon_explosion_damage(weapons: Option<&BoundWeapons<'_>>, weapon: u32) -> (i32, i32) {
    weapons
        .and_then(|w| w.row(weapon).and_then(|weapon| weapon.event_facts()))
        .map(|f| (f.explosion_inner_damage, f.explosion_outer_damage))
        .unwrap_or((0, 0))
}

fn weapon_hit_damage(weapons: Option<&BoundWeapons<'_>>, weapon: u32) -> i32 {
    weapons
        .and_then(|w| w.row(weapon).and_then(|weapon| weapon.event_facts()))
        .map(|f| f.damage)
        .unwrap_or(0)
}

fn axis_from_rotation(rot: Quat) -> [[f32; 3]; 3] {
    let m = Mat3::from_quat(rot);
    [
        m.x_axis.to_array(),
        m.y_axis.to_array(),
        m.z_axis.to_array(),
    ]
}

struct DynEntBlast {
    origin: Vec3,
    inner: f32,
    outer: f32,
    explicit: Vec3,
    dvars: ExplosionDvars,
    inner_damage: i32,
    outer_damage: i32,
}

struct DynEntTarget<'a> {
    entity: Entity,
    inst: &'a mut WorldDynEntInstance,
    transform: &'a LocalPose,
    visibility: &'a mut SceneVisibility,
}

impl DynEntTarget<'_> {
    fn kill(
        &mut self,
        phys: &mut DynEntPhysWorld,
        host: Option<&mut HostFxSystem>,
        fx: Option<&PreparedFxCatalog>,
        scene: Option<&WorldScene>,
        marks: &EntityMarks,
    ) {
        let entity = self.entity;
        let inst = &mut *self.inst;
        let transform = self.transform;
        let visibility = &mut *self.visibility;

        inst.dead = true;
        inst.health = 0;
        *visibility = SceneVisibility::Hidden;
        phys.destroy_body(entity);
        let Some(name) = inst.destroy_fx.as_deref() else {
            return;
        };
        let Some(host) = host else {
            return;
        };
        let Some(fx) = fx else {
            return;
        };
        let cache = FxElemInfoCache::default();
        let _ = play_named_oriented_in_world(
            &mut host.0,
            &fx.0,
            &cache,
            fx.0.map_fx_name(name),
            transform.translation.to_array(),
            axis_from_rotation(transform.rotation),
            FrontendFxScene::wrap(scene, marks)
                .as_ref()
                .map(|s| s as &dyn render_fx::present::FxScene),
        );
    }

    fn apply_radius_hit(
        &mut self,
        blast: &DynEntBlast,
        impulses: &mut MessageWriter<DynEntPhysImpulse>,
    ) -> bool {
        let entity = self.entity;
        let inst = &mut *self.inst;
        let transform = self.transform;
        let DynEntBlast {
            origin,
            inner,
            outer,
            explicit,
            dvars,
            inner_damage,
            outer_damage,
        } = *blast;

        if inst.dead {
            return false;
        }
        let dist = transform.translation.distance(origin);
        let falloff = ExplosionFalloff {
            inner_radius: inner,
            outer_radius: outer,
            magnitude: 1.0,
        };
        let Some(scale) = falloff.at_distance(dist) else {
            return false;
        };
        if let Some(preset) = can_wake(inst)
            && let Some(impulse) = explosion_impulse(
                origin,
                transform.translation,
                falloff,
                preset.explosive_force_scale,
                explicit,
                false,
                dvars,
            )
        {
            impulses.write(DynEntPhysImpulse { entity, impulse });
        }
        if !is_destroyable(inst.ty) {
            return false;
        }
        let damage = explosion_damage(inner_damage, outer_damage, scale);
        apply_health(&mut inst.health, damage)
    }
}

#[derive(SystemParam)]
pub(crate) struct DynEntDamageTargets<'w, 's> {
    instances: Query<
        'w,
        's,
        (
            Entity,
            &'static mut WorldDynEntInstance,
            &'static LocalPose,
            &'static mut SceneVisibility,
        ),
        With<DynEntModelEntity>,
    >,
    impulses: MessageWriter<'w, DynEntPhysImpulse>,
    phys: ResMut<'w, DynEntPhysWorld>,
    host: Option<ResMut<'w, HostFxSystem>>,
    fx: Option<Res<'w, PreparedFxCatalog>>,
    scene: Option<Res<'w, WorldScene>>,
    entity_marks: Res<'w, EntityMarks>,
}

pub(crate) fn on_entity_explosion(
    explosion: On<EntityExplosion>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    mut broadphase: ResMut<DynEntWakeBroadphase>,
    targets: DynEntDamageTargets,
) {
    let DynEntDamageTargets {
        mut instances,
        mut impulses,
        mut phys,
        mut host,
        fx,
        scene,
        entity_marks,
    } = targets;

    let weapons = weapons.as_deref().map(|weapons| weapons.bound());
    let payload = explosion.event.payload;
    let Some((inner, outer)) = weapon_radii(weapons.as_ref(), payload.weapon) else {
        return;
    };
    let (inner_damage, outer_damage) = weapon_explosion_damage(weapons.as_ref(), payload.weapon);
    let origin = Vec3::from_array(payload.origin);
    let explicit = if matches!(
        explosion.event.event,
        EntityEventKind::GRENADE_EXPLODE
            | EntityEventKind::ROCKET_EXPLODE
            | EntityEventKind::ROCKET_EXPLODE_NOMARKS
            | EntityEventKind::FLASHBANG_EXPLODE
    ) {
        Vec3::ZERO
    } else {
        Vec3::from_array(payload.direction)
    };
    let mut host = host.as_deref_mut();
    let fx = fx.as_deref();
    let scene = scene.as_deref();
    let marks = entity_marks.as_ref();
    let started = Instant::now();
    if let Some(candidates) = broadphase.sphere_candidates(origin, outer) {
        for &entity in candidates {
            let Ok((entity, mut inst, transform, mut visibility)) = instances.get_mut(entity)
            else {
                continue;
            };
            let mut target = DynEntTarget {
                entity,
                inst: &mut inst,
                transform,
                visibility: &mut visibility,
            };
            let phys = phys.as_mut();
            let host = host.as_deref_mut();
            if target.apply_radius_hit(
                &DynEntBlast {
                    origin,
                    inner,
                    outer,
                    explicit,
                    dvars: GRENADE_EXPLODE_DVARS,
                    inner_damage,
                    outer_damage,
                },
                &mut impulses,
            ) {
                target.kill(phys, host, fx, scene, marks);
            }
        }
    } else {
        for (entity, mut inst, transform, mut visibility) in &mut instances {
            let mut target = DynEntTarget {
                entity,
                inst: &mut inst,
                transform,
                visibility: &mut visibility,
            };
            let phys = phys.as_mut();
            let host = host.as_deref_mut();
            if target.apply_radius_hit(
                &DynEntBlast {
                    origin,
                    inner,
                    outer,
                    explicit,
                    dvars: GRENADE_EXPLODE_DVARS,
                    inner_damage,
                    outer_damage,
                },
                &mut impulses,
            ) {
                target.kill(phys, host, fx, scene, marks);
            }
        }
    }
    broadphase.query_ms += started.elapsed().as_secs_f32() * 1000.0;
}

struct DynEntSegmentHit {
    entity: Entity,
    pose: Vec3,
    bullet_scale: f32,
}

fn closest_segment_hit(
    start: Vec3,
    end: Vec3,
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    broadphase: &mut DynEntWakeBroadphase,
    instances: &Query<
        (
            Entity,
            &mut WorldDynEntInstance,
            &LocalPose,
            &mut SceneVisibility,
        ),
        With<DynEntModelEntity>,
    >,
) -> Option<DynEntSegmentHit> {
    let mut best: Option<(f32, Entity, Vec3, f32)> = None;
    let started = Instant::now();
    if let Some(candidates) = broadphase.segment_candidates(start, end) {
        for &entity in candidates {
            let Ok((entity, inst, transform, _)) = instances.get(entity) else {
                continue;
            };
            let Some(preset) = can_wake(inst) else {
                continue;
            };
            let radius = xmodel_radius(catalog, &inst.current_model).max(1.0);
            let Some(t) = segment_hits_sphere(start, end, transform.translation, radius) else {
                continue;
            };
            if best.is_none_or(|(best_t, _, _, _)| t < best_t) {
                best = Some((t, entity, transform.translation, preset.bullet_force_scale));
            }
        }
    } else {
        for (entity, inst, transform, _) in instances {
            let Some(preset) = can_wake(inst) else {
                continue;
            };
            let radius = xmodel_radius(catalog, &inst.current_model).max(1.0);
            let Some(t) = segment_hits_sphere(start, end, transform.translation, radius) else {
                continue;
            };
            if best.is_none_or(|(best_t, _, _, _)| t < best_t) {
                best = Some((t, entity, transform.translation, preset.bullet_force_scale));
            }
        }
    }
    broadphase.query_ms += started.elapsed().as_secs_f32() * 1000.0;
    best.map(|(_, entity, pose, bullet_scale)| DynEntSegmentHit {
        entity,
        pose,
        bullet_scale,
    })
}

impl DynEntSegmentHit {
    fn apply<'a>(
        self,
        start: Vec3,
        end: Vec3,
        damage: i32,
        instances: &'a mut Query<
            (
                Entity,
                &mut WorldDynEntInstance,
                &LocalPose,
                &mut SceneVisibility,
            ),
            With<DynEntModelEntity>,
        >,
        impulses: &mut MessageWriter<DynEntPhysImpulse>,
    ) -> Option<DynEntTarget<'a>> {
        let Self {
            entity,
            pose,
            bullet_scale,
        } = self;

        let mut dir = end - start;
        if dir.length_squared() < 1e-12 {
            dir = pose - start;
        }
        if let Some(impulse) = bullet_impulse(dir, bullet_scale) {
            impulses.write(DynEntPhysImpulse { entity, impulse });
        }
        let Ok((_, mut inst, transform, visibility)) = instances.get_mut(entity) else {
            return None;
        };
        if !is_destroyable(inst.ty) {
            return None;
        }
        if apply_health(&mut inst.health, damage) {
            Some(DynEntTarget {
                entity,
                inst: inst.into_inner(),
                transform,
                visibility: visibility.into_inner(),
            })
        } else {
            None
        }
    }
}

pub(crate) fn hit_dyn_ents_from_pellets(
    mut hits: MessageReader<net::AcceptedImpact>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    catalog: Option<Res<frame::FrameValue<assets::PreparedSceneModels>>>,
    mut broadphase: ResMut<DynEntWakeBroadphase>,
    targets: DynEntDamageTargets,
) {
    let DynEntDamageTargets {
        mut instances,
        mut impulses,
        mut phys,
        mut host,
        fx,
        scene,
        entity_marks,
    } = targets;

    let catalog = catalog.as_deref().map(|prepared| &prepared.0);
    let fx = fx.as_deref();
    let scene = scene.as_deref();
    let marks = entity_marks.as_ref();
    for hit in hits.read() {
        let direct = closest_segment_hit(
            Vec3::from_array(hit.record.start),
            Vec3::from_array(hit.record.end),
            catalog,
            &mut broadphase,
            &instances,
        );
        let weapons = weapons.as_deref().map(|weapons| weapons.bound());
        if let Some(direct) = direct {
            let start = Vec3::from_array(hit.record.start);
            let end = Vec3::from_array(hit.record.end);
            let damage = weapon_hit_damage(weapons.as_ref(), hit.record.weapon);
            let phys = phys.as_mut();
            let host = host.as_deref_mut();
            if let Some(mut target) =
                direct.apply(start, end, damage, &mut instances, &mut impulses)
            {
                target.kill(phys, host, fx, scene, marks);
            }
        }
        let Some((inner, outer)) = weapon_radii(weapons.as_ref(), hit.record.weapon) else {
            continue;
        };
        let (inner_damage, outer_damage) =
            weapon_explosion_damage(weapons.as_ref(), hit.record.weapon);
        let origin = Vec3::from_array(hit.record.end);
        let started = Instant::now();
        if let Some(candidates) = broadphase.sphere_candidates(origin, outer) {
            for &entity in candidates {
                let Ok((entity, mut inst, transform, mut visibility)) = instances.get_mut(entity)
                else {
                    continue;
                };
                let mut target = DynEntTarget {
                    entity,
                    inst: &mut inst,
                    transform,
                    visibility: &mut visibility,
                };
                let phys = phys.as_mut();
                let host = host.as_deref_mut();
                if target.apply_radius_hit(
                    &DynEntBlast {
                        origin,
                        inner,
                        outer,
                        explicit: Vec3::ZERO,
                        dvars: EXPLODING_BULLET_DVARS,
                        inner_damage,
                        outer_damage,
                    },
                    &mut impulses,
                ) {
                    target.kill(phys, host, fx, scene, marks);
                }
            }
        } else {
            for (entity, mut inst, transform, mut visibility) in &mut instances {
                let mut target = DynEntTarget {
                    entity,
                    inst: &mut inst,
                    transform,
                    visibility: &mut visibility,
                };
                let phys = phys.as_mut();
                let host = host.as_deref_mut();
                if target.apply_radius_hit(
                    &DynEntBlast {
                        origin,
                        inner,
                        outer,
                        explicit: Vec3::ZERO,
                        dvars: EXPLODING_BULLET_DVARS,
                        inner_damage,
                        outer_damage,
                    },
                    &mut impulses,
                ) {
                    target.kill(phys, host, fx, scene, marks);
                }
            }
        }
        broadphase.query_ms += started.elapsed().as_secs_f32() * 1000.0;
    }
}

pub(crate) fn on_entity_event_sound(
    sound: On<EntityEventSound>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    catalog: Option<Res<frame::FrameValue<assets::PreparedSceneModels>>>,
    mut broadphase: ResMut<DynEntWakeBroadphase>,
    targets: DynEntDamageTargets,
) {
    let DynEntDamageTargets {
        mut instances,
        mut impulses,
        mut phys,
        mut host,
        fx,
        scene,
        entity_marks,
    } = targets;

    if sound.event.event != EntityEventKind::MELEE_HIT {
        return;
    }
    let weapons = weapons.as_deref().map(|weapons| weapons.bound());
    let payload = sound.event.payload;
    let start = Vec3::from_array(payload.origin2);
    let end = Vec3::from_array(payload.origin);
    let catalog = catalog.as_deref().map(|prepared| &prepared.0);
    let host = host.as_deref_mut();
    let fx = fx.as_deref();
    let scene = scene.as_deref();
    let marks = entity_marks.as_ref();
    let Some(direct) = closest_segment_hit(start, end, catalog, &mut broadphase, &instances) else {
        return;
    };
    let damage = weapon_hit_damage(weapons.as_ref(), payload.weapon);
    let phys = phys.as_mut();
    if let Some(mut target) = direct.apply(start, end, damage, &mut instances, &mut impulses) {
        target.kill(phys, host, fx, scene, marks);
    }
}

pub(crate) fn wake_player_overlap(
    prediction: Option<Res<ClientPredictionState>>,
    world: Res<DynEntPhysWorld>,
    catalog: Option<Res<frame::FrameValue<assets::PreparedSceneModels>>>,
    instances: Query<(Entity, &WorldDynEntInstance, &LocalPose), With<DynEntModelEntity>>,
    mut impulses: MessageWriter<DynEntPhysImpulse>,
) {
    let Some(ps) = prediction.as_ref().and_then(|p| p.0.predicted_local()) else {
        return;
    };
    let vel = Vec3::from_array(ps.velocity);
    if vel.length() < PLAYER_WAKE_SPEED {
        return;
    }
    let origin = Vec3::from_array(ps.origin);
    let mins = origin + PLAYER_MINS;
    let maxs = origin + PLAYER_MAXS;
    let catalog = catalog.as_deref().map(|prepared| &prepared.0);
    for (entity, inst, transform) in &instances {
        if inst.ty != asset_world::DynEntType::Clutter || world.is_awake(entity) {
            continue;
        }
        let Some(preset) = can_wake(inst) else {
            continue;
        };
        let radius = xmodel_radius(catalog, &inst.current_model).max(1.0);
        if !aabb_sphere_overlap(mins, maxs, transform.translation, radius) {
            continue;
        }
        impulses.write(DynEntPhysImpulse {
            entity,
            impulse: vel * preset.mass,
        });
    }
}

fn on_physics_sphere(
    sphere: On<EntityPhysicsSphere>,
    instances: Query<(Entity, &WorldDynEntInstance, &LocalPose), With<DynEntModelEntity>>,
    mut impulses: MessageWriter<DynEntPhysImpulse>,
) {
    if !sphere.origin.iter().all(|v| v.is_finite())
        || !sphere.outer_radius.is_finite()
        || !sphere.inner_radius.is_finite()
        || !sphere.magnitude.is_finite()
        || sphere.inner_radius < 0.0
        || sphere.outer_radius < sphere.inner_radius
    {
        return;
    }
    let origin = Vec3::from_array(sphere.origin);
    for (entity, inst, transform) in &instances {
        let Some(preset) = can_wake(inst) else {
            continue;
        };
        if let Some(impulse) = explosion_impulse(
            origin,
            transform.translation,
            ExplosionFalloff {
                inner_radius: sphere.inner_radius,
                outer_radius: sphere.outer_radius,
                magnitude: sphere.magnitude,
            },
            preset.explosive_force_scale,
            Vec3::ZERO,
            false,
            GRENADE_EXPLODE_DVARS,
        ) {
            impulses.write(DynEntPhysImpulse { entity, impulse });
        }
    }
}

#[derive(Resource, Default)]
struct DynEntPresentationCheckpoint {
    initial: HashMap<Entity, (WorldDynEntInstance, LocalPose, SceneVisibility)>,
}

fn reconstruct_dyn_ent_presentation(
    mut reset: MessageReader<net::ImpactReconstruction>,
    mut checkpoint: ResMut<DynEntPresentationCheckpoint>,
    mut instances: Query<
        (
            Entity,
            &mut WorldDynEntInstance,
            &mut LocalPose,
            &mut SceneVisibility,
        ),
        With<DynEntModelEntity>,
    >,
    mut physics: ResMut<DynEntPhysWorld>,
    mut impulses: ResMut<Messages<DynEntPhysImpulse>>,
) {
    let reset = reset.read().count() != 0;
    checkpoint
        .initial
        .retain(|entity, _| instances.contains(*entity));
    for (entity, mut instance, mut transform, mut visibility) in &mut instances {
        let initial = checkpoint
            .initial
            .entry(entity)
            .or_insert_with(|| (instance.clone(), *transform, *visibility));
        if reset {
            *instance = initial.0.clone();
            *transform = initial.1;
            *visibility = initial.2;
        }
    }
    if reset {
        physics.reset_presentation();
        impulses.clear();
    }
}

pub fn register_dyn_ent_wake(app: &mut App) {
    app.scoped::<DynEntWakeBroadphase>(frame::MatchScope::Live)
        .scoped::<DynEntPresentationCheckpoint>(frame::MatchScope::Live)
        .add_systems(
            Update,
            reconstruct_dyn_ent_presentation
                .in_set(frame::InMatch)
                .in_set(net::ClientSet::Present)
                .before(rebuild_dyn_ent_wake_broadphase),
        )
        .add_observer(on_entity_explosion)
        .add_observer(on_physics_sphere)
        .add_observer(on_entity_event_sound)
        .add_systems(
            Update,
            rebuild_dyn_ent_wake_broadphase
                .in_set(frame::InMatch)
                .in_set(net::ClientSet::Present)
                .before(hit_dyn_ents_from_pellets),
        )
        .add_systems(
            Update,
            hit_dyn_ents_from_pellets
                .in_set(frame::InMatch)
                .in_set(net::ClientSet::Present),
        )
        .add_systems(
            Update,
            wake_player_overlap
                .in_set(frame::InMatch)
                .in_set(net::ClientSet::Present)
                .before(render_anim::occupancy::dyn_ent_phys::step_phys_world0),
        );
}
