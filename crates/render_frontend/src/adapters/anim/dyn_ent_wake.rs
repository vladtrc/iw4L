use std::collections::HashMap;

use assets::BoundWeapons;
use entity_iw4::EntityEventKind;
use frame::pose::LocalPose;
use glam::prelude::*;
use net::{EntityEventSound, EntityExplosion, EntityPhysicsSphere};

use crate::adapters::anim::dyn_ent::xmodel_radius;
use crate::adapters::anim::dyn_ent_phys::{DynEntPhysImpulse, DynEntPhysWorld};
use crate::adapters::fx::present::{FxElemInfoCache, play_named_oriented_in_world};
use crate::adapters::fx::world_mark::FrontendFxScene;
use crate::prepare::scene::world::{WorldDynEntInstance, WorldScene};
use crate::presentation_fx::{EntityMarks, HostFxSystem, PreparedFxCatalog};
use crate::scene::camera_state::SceneVisibility;
use crate::scene::{WorldDynEntEntry, WorldDynEntId, WorldDynEntStore};

pub const DYNENT_BULLET_FORCE: f32 = 1000.0;
pub const DYNENT_EXPLODE_FORCE: f32 = 12500.0;
pub const DYNENT_EXPLODE_UPBIAS: f32 = 0.5;
pub const DYNENT_EXPLODE_MIN_FORCE: f32 = 40.0;
pub const DYNENT_EXPLODING_BULLET_FORCE: f32 = 3500.0;
pub const DYNENT_EXPLODING_BULLET_MIN_FORCE: f32 = 5.0;

const PLAYER_MINS: Vec3 = Vec3::new(-15.0, -15.0, 0.0);
const PLAYER_MAXS: Vec3 = Vec3::new(15.0, 15.0, 70.0);
const PLAYER_WAKE_SPEED: f32 = 12.0;
const DYNENT_WAKE_CELL_SIZE: f32 = 256.0;
const DYNENT_WAKE_MAX_QUERY_CELLS: i64 = 4096;

#[derive(Debug, Default)]
pub struct DynEntWakeBroadphase {
    entries: Vec<DynEntWakeEntry>,
    cells: HashMap<(i32, i32, i32), Vec<usize>>,
    marks: Vec<u32>,
    candidate_indices: Vec<usize>,
    candidates: Vec<WorldDynEntId>,
    generation: u32,
    built: bool,
}

#[derive(Clone, Copy, Debug)]
struct DynEntWakeEntry {
    entity: WorldDynEntId,
    center: Vec3,
    radius: f32,
}

fn wake_cell_bounds(mins: Vec3, maxs: Vec3) -> Option<((i32, i32, i32), (i32, i32, i32))> {
    if !mins.is_finite() || !maxs.is_finite() {
        return None;
    }
    let cell = |v: f32| (v / DYNENT_WAKE_CELL_SIZE).floor() as i32;
    Some((
        (cell(mins.x), cell(mins.y), cell(mins.z)),
        (cell(maxs.x), cell(maxs.y), cell(maxs.z)),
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
    }

    fn query_aabb(&mut self, mins: Vec3, maxs: Vec3) -> Option<&[WorldDynEntId]> {
        let (lo, hi) = wake_cell_bounds(mins, maxs)?;
        if !self.built || wake_query_cell_n(lo, hi) > DYNENT_WAKE_MAX_QUERY_CELLS {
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
                        if self.marks[index] != self.generation {
                            self.marks[index] = self.generation;
                            self.candidate_indices.push(index);
                        }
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

fn visit_candidates(
    instances: &WorldDynEntStore,
    candidates: Option<&[WorldDynEntId]>,
    mut visit: impl FnMut(&WorldDynEntEntry),
) {
    if let Some(ids) = candidates {
        for &id in ids {
            if let Some(entry) = instances.get(id) {
                visit(entry);
            }
        }
    } else {
        for entry in instances.iter() {
            visit(entry);
        }
    }
}

fn visit_candidates_mut(
    instances: &mut WorldDynEntStore,
    candidates: Option<&[WorldDynEntId]>,
    mut visit: impl FnMut(&mut WorldDynEntEntry),
) {
    if let Some(ids) = candidates {
        for &id in ids {
            if let Some(entry) = instances.get_mut(id) {
                visit(entry);
            }
        }
    } else {
        for entry in instances.iter_mut() {
            visit(entry);
        }
    }
}

fn scene_model_catalog(
    frontend: &crate::RenderFrontendState,
) -> Option<&asset_world::MapXModelSceneCatalog> {
    frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref())
}

pub(crate) fn rebuild_dyn_ent_wake_broadphase(
    scene: &crate::scene::RenderSceneState,
    frontend: &mut crate::RenderFrontendState,
) {
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    frontend
        .dyn_ent_wake_broadphase
        .rebuild(scene.dyn_ents.iter().map(|entry| {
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
        if self.outer_radius <= 0.0 || dist >= self.outer_radius {
            return None;
        }
        let mut scale = self.magnitude;
        if dist > self.inner_radius && self.inner_radius < self.outer_radius {
            scale = (scale * (dist - self.outer_radius) / (self.inner_radius - self.outer_radius))
                .max(0.0);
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

fn explosion_impulse(
    origin: Vec3,
    pose: Vec3,
    falloff: ExplosionFalloff,
    explosive_scale: f32,
    explicit: Vec3,
    dvars: ExplosionDvars,
) -> Option<Vec3> {
    if !origin.is_finite() || !pose.is_finite() {
        return None;
    }
    let force = falloff.at_distance(pose.distance(origin))? * explosive_scale * dvars.force;
    if !force.is_finite() || force <= 0.0 {
        return None;
    }
    let dir = if explicit.length_squared() > 0.0 {
        explicit
    } else {
        if force < dvars.min_force {
            return None;
        }
        let mut n = (pose - origin).try_normalize().unwrap_or(Vec3::Z);
        n.z += dvars.upbias;
        n.try_normalize()?
    };
    Some(dir * force)
}

fn segment_hits_sphere(start: Vec3, end: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let d = end - start;
    let len2 = d.length_squared();
    let t = if len2 < 1e-12 {
        0.0
    } else {
        ((center - start).dot(d) / len2).clamp(0.0, 1.0)
    };
    let p = start + d * t;
    (p.distance_squared(center) <= radius * radius).then_some(t)
}

fn aabb_sphere_overlap(mins: Vec3, maxs: Vec3, center: Vec3, radius: f32) -> bool {
    center.clamp(mins, maxs).distance_squared(center) <= radius * radius
}

fn can_wake(inst: &WorldDynEntInstance) -> Option<&asset_world::OwnedPhysPreset> {
    if inst.dead || !asset_world::dyn_ent_props(inst.ty)?.use_physics {
        return None;
    }
    inst.phys_preset.as_ref().filter(|preset| preset.mass > 0.0)
}

fn weapon_facts(
    weapons: Option<&BoundWeapons<'_>>,
    weapon: u32,
) -> Option<asset_game::WeaponEventFacts> {
    weapons?.row(weapon)?.event_facts()
}

fn weapon_radii(weapons: Option<&BoundWeapons<'_>>, weapon: u32) -> Option<(f32, f32)> {
    let facts = weapon_facts(weapons, weapon)?;
    let outer = facts.explosion_radius.max(0) as f32;
    (outer > 0.0).then(|| ((facts.explosion_radius_min.max(0) as f32).min(outer), outer))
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

fn kill_dyn_ent(
    entry: &mut WorldDynEntEntry,
    phys: &mut DynEntPhysWorld,
    host: Option<&mut HostFxSystem>,
    fx: Option<&PreparedFxCatalog>,
    scene: Option<&WorldScene>,
    marks: &EntityMarks,
) {
    entry.instance.dead = true;
    entry.instance.health = 0;
    entry.visibility = SceneVisibility::Hidden;
    entry.dirty = true;
    phys.destroy_body(entry.id);
    let (Some(name), Some(host), Some(fx)) = (entry.instance.destroy_fx.as_deref(), host, fx)
    else {
        return;
    };
    let cache = FxElemInfoCache::default();
    let _ = play_named_oriented_in_world(
        &mut host.0,
        &fx.0,
        &cache,
        fx.0.map_fx_name(name),
        entry.pose.translation.to_array(),
        axis_from_rotation(entry.pose.rotation),
        FrontendFxScene::wrap(scene, marks)
            .as_ref()
            .map(|s| s as &dyn crate::presentation_fx::present::FxScene),
    );
}

fn apply_radius_hit(
    entry: &mut WorldDynEntEntry,
    blast: &DynEntBlast,
    impulses: &mut Vec<DynEntPhysImpulse>,
) -> bool {
    if entry.instance.dead {
        return false;
    }
    let falloff = ExplosionFalloff {
        inner_radius: blast.inner,
        outer_radius: blast.outer,
        magnitude: 1.0,
    };
    let Some(scale) = falloff.at_distance(entry.pose.translation.distance(blast.origin)) else {
        return false;
    };
    if let Some(preset) = can_wake(&entry.instance)
        && let Some(impulse) = explosion_impulse(
            blast.origin,
            entry.pose.translation,
            falloff,
            preset.explosive_force_scale,
            blast.explicit,
            blast.dvars,
        )
    {
        impulses.push(DynEntPhysImpulse {
            entity: entry.id,
            impulse,
        });
    }
    if !is_destroyable(entry.instance.ty) {
        return false;
    }
    let damage = explosion_damage(blast.inner_damage, blast.outer_damage, scale);
    apply_health(&mut entry.instance.health, damage)
}

fn apply_blast_to_dyn_ents(
    blast: &DynEntBlast,
    instances: &mut WorldDynEntStore,
    broadphase: &mut DynEntWakeBroadphase,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    world_scene: Option<&WorldScene>,
) {
    let candidates = broadphase.sphere_candidates(blast.origin, blast.outer);
    visit_candidates_mut(instances, candidates, |entry| {
        if apply_radius_hit(entry, blast, &mut anim.dyn_ent_phys_impulses) {
            kill_dyn_ent(
                entry,
                &mut anim.dyn_ent_phys_world,
                Some(&mut fx.host_fx_system),
                fx.prepared_catalog.as_ref(),
                world_scene,
                &fx.entity_marks,
            );
        }
    });
}

fn apply_segment_hit(
    start: Vec3,
    end: Vec3,
    damage: i32,
    instances: &mut WorldDynEntStore,
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    broadphase: &mut DynEntWakeBroadphase,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    world_scene: Option<&WorldScene>,
) {
    let mut best: Option<(f32, WorldDynEntId, Vec3, f32)> = None;
    let candidates = broadphase.segment_candidates(start, end);
    visit_candidates(instances, candidates, |entry| {
        let Some(preset) = can_wake(&entry.instance) else {
            return;
        };
        let radius = xmodel_radius(catalog, &entry.instance.current_model).max(1.0);
        let Some(t) = segment_hits_sphere(start, end, entry.pose.translation, radius) else {
            return;
        };
        if best.is_none_or(|(best_t, _, _, _)| t < best_t) {
            best = Some((
                t,
                entry.id,
                entry.pose.translation,
                preset.bullet_force_scale,
            ));
        }
    });
    let Some((_, entity, pose, bullet_scale)) = best else {
        return;
    };
    let mut dir = end - start;
    if dir.length_squared() < 1e-12 {
        dir = pose - start;
    }
    if let Some(dir) = dir.try_normalize() {
        anim.dyn_ent_phys_impulses.push(DynEntPhysImpulse {
            entity,
            impulse: dir * DYNENT_BULLET_FORCE * bullet_scale,
        });
    }
    if let Some(entry) = instances.get_mut(entity)
        && is_destroyable(entry.instance.ty)
        && apply_health(&mut entry.instance.health, damage)
    {
        kill_dyn_ent(
            entry,
            &mut anim.dyn_ent_phys_world,
            Some(&mut fx.host_fx_system),
            fx.prepared_catalog.as_ref(),
            world_scene,
            &fx.entity_marks,
        );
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
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let payload = explosion.event.payload;
    let Some((inner, outer)) = weapon_radii(weapons.as_ref(), payload.weapon) else {
        return;
    };
    let (inner_damage, outer_damage) = weapon_facts(weapons.as_ref(), payload.weapon)
        .map(|f| (f.explosion_inner_damage, f.explosion_outer_damage))
        .unwrap_or((0, 0));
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
    apply_blast_to_dyn_ents(
        &DynEntBlast {
            origin: Vec3::from_array(payload.origin),
            inner,
            outer,
            explicit,
            dvars: GRENADE_EXPLODE_DVARS,
            inner_damage,
            outer_damage,
        },
        &mut scene.dyn_ents,
        &mut frontend.dyn_ent_wake_broadphase,
        anim,
        fx,
        frontend.world_scene.as_ref(),
    );
}

pub(crate) fn hit_dyn_ents_from_pellets(
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    let world_scene = frontend.world_scene.as_ref();
    let broadphase = &mut frontend.dyn_ent_wake_broadphase;
    for hit in net.accepted_impacts.drain(..) {
        let start = Vec3::from_array(hit.record.start);
        let end = Vec3::from_array(hit.record.end);
        let facts = weapon_facts(weapons.as_ref(), hit.record.weapon);
        apply_segment_hit(
            start,
            end,
            facts.map_or(0, |f| f.damage),
            &mut scene.dyn_ents,
            catalog,
            broadphase,
            anim,
            fx,
            world_scene,
        );
        let Some((inner, outer)) = weapon_radii(weapons.as_ref(), hit.record.weapon) else {
            continue;
        };
        let (inner_damage, outer_damage) = facts
            .map(|f| (f.explosion_inner_damage, f.explosion_outer_damage))
            .unwrap_or((0, 0));
        apply_blast_to_dyn_ents(
            &DynEntBlast {
                origin: end,
                inner,
                outer,
                explicit: Vec3::ZERO,
                dvars: EXPLODING_BULLET_DVARS,
                inner_damage,
                outer_damage,
            },
            &mut scene.dyn_ents,
            broadphase,
            anim,
            fx,
            world_scene,
        );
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
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let payload = sound.event.payload;
    let damage = weapon_facts(weapons.as_ref(), payload.weapon).map_or(0, |f| f.damage);
    let catalog = frontend
        .prepared_scene_models
        .as_ref()
        .map(|prepared| prepared.0.as_ref());
    let world_scene = frontend.world_scene.as_ref();
    apply_segment_hit(
        Vec3::from_array(payload.origin2),
        Vec3::from_array(payload.origin),
        damage,
        &mut scene.dyn_ents,
        catalog,
        &mut frontend.dyn_ent_wake_broadphase,
        anim,
        fx,
        world_scene,
    );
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
    let falloff = ExplosionFalloff {
        inner_radius: sphere.inner_radius,
        outer_radius: sphere.outer_radius,
        magnitude: sphere.magnitude,
    };
    for entry in scene.dyn_ents.iter() {
        let Some(preset) = can_wake(&entry.instance) else {
            continue;
        };
        if let Some(impulse) = explosion_impulse(
            origin,
            entry.pose.translation,
            falloff,
            preset.explosive_force_scale,
            Vec3::ZERO,
            GRENADE_EXPLODE_DVARS,
        ) {
            anim.dyn_ent_phys_impulses.push(DynEntPhysImpulse {
                entity: entry.id,
                impulse,
            });
        }
    }
}

#[derive(Default)]
pub(crate) struct DynEntPresentationCheckpoint {
    initial: HashMap<WorldDynEntId, (WorldDynEntInstance, LocalPose, SceneVisibility)>,
}

pub(crate) fn run_wake_player_overlap(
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
    let catalog = scene_model_catalog(frontend);
    for entry in scene.dyn_ents.iter() {
        if entry.instance.ty != asset_world::DynEntType::Clutter
            || anim.dyn_ent_phys_world.is_awake(entry.id)
        {
            continue;
        }
        let Some(preset) = can_wake(&entry.instance) else {
            continue;
        };
        let radius = xmodel_radius(catalog, &entry.instance.current_model).max(1.0);
        if aabb_sphere_overlap(mins, maxs, entry.pose.translation, radius) {
            anim.dyn_ent_phys_impulses.push(DynEntPhysImpulse {
                entity: entry.id,
                impulse: vel * preset.mass,
            });
        }
    }
}

pub(crate) fn run_reconstruct_dyn_ent_presentation(
    scene: &mut crate::scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
) {
    let reset = net.impact_reconstruction.drain(..).count() != 0;
    let checkpoint = &mut frontend.dyn_ent_presentation_checkpoint;
    let instances = &mut scene.dyn_ents;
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
        anim.dyn_ent_phys_world.reset_presentation();
        anim.dyn_ent_phys_impulses.clear();
    }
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
