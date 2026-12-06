use frame::pose::LocalPose;
use crate::scene::camera_state::SceneVisibility;
use std::collections::HashMap;
use std::time::Instant;

use entity_iw4::EntityEventKind;
use glam::prelude::*;

use crate::adapters::anim::dyn_ent::xmodel_radius;
use crate::adapters::anim::dyn_ent_phys::{DynEntPhysImpulse, DynEntPhysWorld};
use crate::adapters::fx::present::{FxElemInfoCache, play_named_oriented_in_world};
use crate::adapters::fx::world_mark::FrontendFxScene;
use crate::prepare::scene::world::{WorldDynEntInstance, WorldScene};
use assets::BoundWeapons;
use net::{EntityEventSound, EntityExplosion, EntityPhysicsSphere};
use crate::presentation_fx::{EntityMarks, HostFxSystem, PreparedFxCatalog};
use crate::scene::{WorldDynEntId, WorldDynEntStore};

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

#[derive(Debug, Default)]
pub struct DynEntWakeBroadphase {
    entries: Vec<DynEntWakeEntry>,
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
    marks: Vec<u32>,
    candidate_indices: Vec<usize>,
    candidates: Vec<WorldDynEntId>,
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
    entity: WorldDynEntId,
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

    fn query_aabb(&mut self, mins: Vec3, maxs: Vec3) -> Option<&[WorldDynEntId]> {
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

    fn segment_candidates(&mut self, start: Vec3, end: Vec3) -> Option<&[WorldDynEntId]> {
        self.query_aabb(start.min(end), start.max(end))
    }

    fn sphere_candidates(&mut self, center: Vec3, radius: f32) -> Option<&[WorldDynEntId]> {
        let extent = Vec3::splat(radius.max(0.0));
        self.query_aabb(center - extent, center + extent)
    }
}

pub(crate) fn rebuild_dyn_ent_wake_broadphase(
    scene: &crate::scene::RenderSceneState,
    frontend: &mut crate::RenderFrontendState,
) {
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    let instances = &scene.dyn_ents;
    let broadphase = &mut frontend.dyn_ent_wake_broadphase;
    broadphase.rebuild(instances.iter().map(|entry| {
        let radius = can_wake(&entry.instance)
            .map(|_| xmodel_radius(catalog, &entry.instance.current_model).max(1.0))
            .unwrap_or(0.0);
        DynEntWakeEntry {
            entity: entry.id,
            center: entry.pose.translation,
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
    entity: WorldDynEntId,
    inst: &'a mut WorldDynEntInstance,
    transform: &'a LocalPose,
    visibility: &'a mut SceneVisibility,
    dirty: &'a mut bool,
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
        *self.dirty = true;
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
                .map(|s| s as &dyn crate::presentation_fx::present::FxScene),
        );
    }

    fn apply_radius_hit(
        &mut self,
        blast: &DynEntBlast,
        impulses: &mut Vec<DynEntPhysImpulse>,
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
            impulses.push(DynEntPhysImpulse { entity, impulse });
        }
        if !is_destroyable(inst.ty) {
            return false;
        }
        let damage = explosion_damage(inner_damage, outer_damage, scale);
        apply_health(&mut inst.health, damage)
    }
}

pub fn on_entity_explosion(
    explosion: &EntityExplosion,
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let instances = &mut scene.dyn_ents;
    let impulses = &mut anim.dyn_ent_phys_impulses;
    let phys = &mut anim.dyn_ent_phys_world;
    let host = &mut fx.host_fx_system;
    let fx_cat = fx.prepared_catalog.as_ref();
    let world_scene = frontend.world_scene.as_ref();
    let marks = &fx.entity_marks;
    let broadphase = &mut frontend.dyn_ent_wake_broadphase;

    let weapons = assets.weapons.map(|weapons| weapons.bound());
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
    let started = Instant::now();
    if let Some(candidates) = broadphase.sphere_candidates(origin, outer) {
        for &entity in candidates {
            let Some(entry) = instances.get_mut(entity) else {
                continue;
            };
            let mut target = DynEntTarget {
                entity: entry.id,
                inst: &mut entry.instance,
                transform: &entry.pose,
                visibility: &mut entry.visibility,
                dirty: &mut entry.dirty,
            };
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
                impulses,
            ) {
                target.kill(phys, Some(host), fx_cat, world_scene, marks);
            }
        }
    } else {
        for entry in instances.iter_mut() {
            let mut target = DynEntTarget {
                entity: entry.id,
                inst: &mut entry.instance,
                transform: &entry.pose,
                visibility: &mut entry.visibility,
                dirty: &mut entry.dirty,
            };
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
                impulses,
            ) {
                target.kill(phys, Some(host), fx_cat, world_scene, marks);
            }
        }
    }
    broadphase.query_ms += started.elapsed().as_secs_f32() * 1000.0;
}

struct DynEntSegmentHit {
    entity: WorldDynEntId,
    pose: Vec3,
    bullet_scale: f32,
}

fn closest_segment_hit(
    start: Vec3,
    end: Vec3,
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    broadphase: &mut DynEntWakeBroadphase,
    instances: &WorldDynEntStore,
) -> Option<DynEntSegmentHit> {
    let mut best: Option<(f32, WorldDynEntId, Vec3, f32)> = None;
    let started = Instant::now();
    if let Some(candidates) = broadphase.segment_candidates(start, end) {
        for &entity in candidates {
            let Some(entry) = instances.get(entity) else {
                continue;
            };
            let inst = &entry.instance;
            let transform = &entry.pose;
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
        for entry in instances.iter() {
            let entity = entry.id;
            let inst = &entry.instance;
            let transform = &entry.pose;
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
        instances: &'a mut WorldDynEntStore,
        impulses: &mut Vec<DynEntPhysImpulse>,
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
            impulses.push(DynEntPhysImpulse { entity, impulse });
        }
        let entry = instances.get_mut(entity)?;
        if !is_destroyable(entry.instance.ty) {
            return None;
        }
        if apply_health(&mut entry.instance.health, damage) {
            Some(DynEntTarget {
                entity,
                inst: &mut entry.instance,
                transform: &entry.pose,
                visibility: &mut entry.visibility,
                dirty: &mut entry.dirty,
            })
        } else {
            None
        }
    }
}

pub(crate) fn hit_dyn_ents_from_pellets(
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let instances = &mut scene.dyn_ents;
    let impulses = &mut anim.dyn_ent_phys_impulses;
    let phys = &mut anim.dyn_ent_phys_world;
    let host = &mut fx.host_fx_system;
    let fx_cat = fx.prepared_catalog.as_ref();
    let world_scene = frontend.world_scene.as_ref();
    let marks = &fx.entity_marks;
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    let broadphase = &mut frontend.dyn_ent_wake_broadphase;
    for hit in net.accepted_impacts.drain(..) {
        let direct = closest_segment_hit(
            Vec3::from_array(hit.record.start),
            Vec3::from_array(hit.record.end),
            catalog,
            broadphase,
            instances,
        );
        let weapons = assets.weapons.map(|weapons| weapons.bound());
        if let Some(direct) = direct {
            let start = Vec3::from_array(hit.record.start);
            let end = Vec3::from_array(hit.record.end);
            let damage = weapon_hit_damage(weapons.as_ref(), hit.record.weapon);
            if let Some(mut target) = direct.apply(start, end, damage, instances, impulses) {
                target.kill(phys, Some(host), fx_cat, world_scene, marks);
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
                let Some(entry) = instances.get_mut(entity) else {
                    continue;
                };
                let mut target = DynEntTarget {
                    entity: entry.id,
                    inst: &mut entry.instance,
                    transform: &entry.pose,
                    visibility: &mut entry.visibility,
                    dirty: &mut entry.dirty,
                };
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
                    impulses,
                ) {
                    target.kill(phys, Some(host), fx_cat, world_scene, marks);
                }
            }
        } else {
            for entry in instances.iter_mut() {
                let mut target = DynEntTarget {
                    entity: entry.id,
                    inst: &mut entry.instance,
                    transform: &entry.pose,
                    visibility: &mut entry.visibility,
                    dirty: &mut entry.dirty,
                };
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
                    impulses,
                ) {
                    target.kill(phys, Some(host), fx_cat, world_scene, marks);
                }
            }
        }
        broadphase.query_ms += started.elapsed().as_secs_f32() * 1000.0;
    }
}

pub fn on_entity_event_sound(
    sound: &EntityEventSound,
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    if sound.event.event != EntityEventKind::MELEE_HIT {
        return;
    }
    let instances = &mut scene.dyn_ents;
    let impulses = &mut anim.dyn_ent_phys_impulses;
    let phys = &mut anim.dyn_ent_phys_world;
    let host = &mut fx.host_fx_system;
    let fx_cat = fx.prepared_catalog.as_ref();
    let world_scene = frontend.world_scene.as_ref();
    let marks = &fx.entity_marks;
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    let broadphase = &mut frontend.dyn_ent_wake_broadphase;

    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let payload = sound.event.payload;
    let start = Vec3::from_array(payload.origin2);
    let end = Vec3::from_array(payload.origin);
    let Some(direct) = closest_segment_hit(start, end, catalog, broadphase, instances) else {
        return;
    };
    let damage = weapon_hit_damage(weapons.as_ref(), payload.weapon);
    if let Some(mut target) = direct.apply(start, end, damage, instances, impulses) {
        target.kill(phys, Some(host), fx_cat, world_scene, marks);
    }
}

pub(crate) fn wake_player_overlap(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    frontend: &crate::RenderFrontendState,
) {
    let Some(ps) = net.client_prediction.0.predicted_local() else {
        return;
    };
    let vel = Vec3::from_array(ps.velocity);
    if vel.length() < PLAYER_WAKE_SPEED {
        return;
    }
    let origin = Vec3::from_array(ps.origin);
    let mins = origin + PLAYER_MINS;
    let maxs = origin + PLAYER_MAXS;
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    let world = &anim.dyn_ent_phys_world;
    let impulses = &mut anim.dyn_ent_phys_impulses;
    for entry in scene.dyn_ents.iter() {
        let entity = entry.id;
        let inst = &entry.instance;
        let transform = &entry.pose;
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
        impulses.push(DynEntPhysImpulse {
            entity,
            impulse: vel * preset.mass,
        });
    }
}

pub fn on_physics_sphere(
    sphere: &EntityPhysicsSphere,
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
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
    for entry in scene.dyn_ents.iter() {
        let entity = entry.id;
        let inst = &entry.instance;
        let transform = &entry.pose;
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
            anim.dyn_ent_phys_impulses
                .push(DynEntPhysImpulse { entity, impulse });
        }
    }
}

#[derive(Default)]
pub(crate) struct DynEntPresentationCheckpoint {
    initial: HashMap<WorldDynEntId, (WorldDynEntInstance, LocalPose, SceneVisibility)>,
}

fn reconstruct_dyn_ent_presentation(
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
) {
    let reset = net.impact_reconstruction.drain(..).count() != 0;
    let checkpoint = &mut frontend.dyn_ent_presentation_checkpoint;
    let instances = &mut scene.dyn_ents;
    let physics = &mut anim.dyn_ent_phys_world;
    let impulses = &mut anim.dyn_ent_phys_impulses;
    checkpoint
        .initial
        .retain(|entity, _| instances.get(*entity).is_some());
    for entry in instances.iter_mut() {
        let initial = checkpoint
            .initial
            .entry(entry.id)
            .or_insert_with(|| (entry.instance.clone(), entry.pose, entry.visibility));
        if reset {
            entry.instance = initial.0.clone();
            entry.pose = initial.1;
            entry.visibility = initial.2;
            entry.dirty = true;
        }
    }
    if reset {
        physics.reset_presentation();
        impulses.clear();
    }
}

pub(crate) fn run_wake_player_overlap(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    frontend: &crate::RenderFrontendState,
) {
    wake_player_overlap(scene, net, anim, frontend);
}

pub(crate) fn run_reconstruct_dyn_ent_presentation(
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
) {
    reconstruct_dyn_ent_presentation(scene, net, anim, frontend);
}

pub(crate) fn run_broadphase_and_pellets(
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    rebuild_dyn_ent_wake_broadphase(scene, frontend);
    hit_dyn_ents_from_pellets(scene, net, anim, fx, frontend, assets);
}
