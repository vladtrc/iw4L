use crate::scene::camera_state::SceneVisibility;
use glam::prelude::*;

use crate::presentation_anim::anim::xmodel_pose::PosedModelSurface;
use crate::presentation_anim::{MissileDrawPlan, MissileOwnerDraw, XMODEL_OBJECT_ID_MISSILE_BASE};
use crate::scene::{
    ModelLightingOwner, SmodelPassMaterial, WorldModelLightingAtlas, XModelSurfaceDraw,
};

use super::item::{
    RigidDrawMeta, RigidSceneSlot, pose_rigid_bind_dobj, push_rigid_scene_submission,
    request_rigid_lighting, rigid_caster_bound, rigid_scene_slot, rigid_world_from_local,
};

pub const MISSILE_LIGHTING_Z_OFS: f32 = 4.0;

#[derive(Default)]
pub struct MissileOccupancy {
    pub rows: Vec<OccupiedMissile>,
}

pub struct OccupiedMissile {
    pub index: usize,
    pub entnum: Option<u32>,
    pub weapon: u32,
    pub ignited: bool,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
    pub name: String,
    pub namespace: asset_core::FamilyId,
    pub lighting_origin: [f32; 3],
    pub lighting_owner: ModelLightingOwner,
}

#[derive(Default)]
pub(crate) struct MissilePoseProduct {
    rows: Vec<MissilePosed>,
    last_probe: Option<(usize, bool, usize)>,
}

struct MissilePosed {
    index: usize,
    entnum: Option<u32>,
    origin: [f32; 3],
    angles: [f32; 3],
    name: String,
    namespace: asset_core::FamilyId,
    lighting_origin: [f32; 3],
    lighting_owner: ModelLightingOwner,
    surfaces: Vec<PosedModelSurface>,
}

#[derive(Default)]
pub struct MissileEffects {
    pub trail_played: bool,
    pub beacon_played: bool,
    pub ignition_played: bool,
    pub ignition_fx_played: bool,
}

#[derive(Default)]
pub struct MissileEffectsStore {
    pub by_entity: std::collections::HashMap<net::CEntityId, MissileEffects>,
}

#[derive(Default)]
pub(crate) struct MissileDrawLocals {
    staged: MissileDrawPlan,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<MissileOwnerDraw>,
}

pub fn missile_lighting_origin(origin: [f32; 3]) -> [f32; 3] {
    [origin[0], origin[1], origin[2] + MISSILE_LIGHTING_Z_OFS]
}

pub fn missile_pose_catalog(
    assets: Option<&assets::PreparedProjectileMeshes>,
) -> Option<&asset_model::ProjectileMeshCatalog> {
    assets.map(|p| &p.0).filter(|c| !c.is_empty())
}

pub fn missile_lighting_atlas<'a>(
    atlas: Option<&'a WorldModelLightingAtlas>,
    scene_atlas: Option<&'a WorldModelLightingAtlas>,
) -> Option<&'a WorldModelLightingAtlas> {
    atlas.or(scene_atlas)
}

pub fn run_occupy_missile_scene_ents(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    anim.missile_occupancy.rows.clear();
    let snapshot = &net.presented;
    let mut rows: Vec<_> = net.centity_slots.iter_projectiles().collect();
    rows.sort_by_key(|(entity, _, identity, _)| {
        (identity.map_or(u16::MAX, |id| id.number()), *entity)
    });
    let at_time = if net.frame_clock.started() {
        net.frame_clock.time()
    } else {
        snapshot.tick().map(sim::level_time_ms).unwrap_or(0)
    };
    let at_time = snapshot.trajectory_time_ms(at_time);
    let bound = assets.weapons.map(|w| w.bound());
    let weapons_reg = bound
        .as_ref()
        .map(|w| w.registry())
        .filter(|r| !r.is_empty());
    let Some(catalog) = missile_pose_catalog(assets.models.map(|s| &s.projectiles)) else {
        return;
    };
    let piloted = snapshot
        .snapshot()
        .and_then(|s| s.meta.for_client(net.local_present_client.0))
        .and_then(|c| c.remote_missile)
        .map(|link| link.projectile);
    let space = net.client_level.content.atlas().map(|atlas| &atlas.space);

    for (index, (entity, motion, identity, runtime)) in rows.iter().enumerate() {
        let entnum = identity.map(|id| id.number());
        let authoritative = entnum.and_then(|n| snapshot.projectile(n));
        if entity_iw4::missile_nodraw(
            runtime.map_or(0, |r| r.next_state.e_flags),
            motion.launch_time,
            at_time,
        )
        .is_some()
            || (piloted.is_some() && authoritative.map(|p| p.id) == piloted)
        {
            continue;
        }
        let Some((ns, name)) = weapons_reg.and_then(|reg| {
            reg.projectile_model_reference_of(assets::projectile_visual_donor(motion.weapon))
        }) else {
            continue;
        };
        let Some(entry) = catalog.get(ns, name).filter(|e| e.skel.pose.is_some()) else {
            continue;
        };
        let origin = match authoritative {
            Some(p) => snapshot.projectile_origin_at(p, at_time),
            None => motion.origin_at(at_time),
        };
        let angles = entity_iw4::evaluate_trajectory(&motion.apos, at_time);
        let lighting_origin = missile_lighting_origin(origin);
        let pose = crate::scene::place_simulation_pose(space, origin, angles);
        let entnum = entnum.map(u32::from);
        if let Some(entnum) = entnum {
            let model = anim.anim_dobj_scene_skels.shared(name, &entry.skel, 0);
            push_rigid_scene_submission(
                &mut anim.scene_submissions,
                entnum,
                pose.origin,
                pose.angles,
                lighting_origin,
                entry.skel.radius,
                vec![model],
                [0; 6],
            );
        }
        anim.missile_occupancy.rows.push(OccupiedMissile {
            index,
            entnum,
            weapon: motion.weapon,
            ignited: weapons_reg
                .and_then(|reg| reg.bind_published_row(motion.weapon).ok())
                .and_then(|w| w.event_facts())
                .is_none_or(|f| {
                    at_time >= motion.spawn_time_ms.saturating_add(f.ignition_delay_ms)
                }),
            origin: pose.origin,
            angles: pose.angles,
            name: name.to_owned(),
            namespace: ns,
            lighting_origin,
            lighting_owner: ModelLightingOwner::Missile(entity.to_bits()),
        });
    }
    for entry in scene.script_models.iter() {
        if entry.visibility == SceneVisibility::Hidden {
            continue;
        }
        let Some(entnum) = entry.instance.gentity_number.map(u32::from) else {
            continue;
        };
        let Some((namespace, name, proj)) = entry
            .instance
            .dobj_state
            .composition
            .models
            .iter()
            .skip(1)
            .find_map(|attached| {
                let weapon = sim::weapon_model_attachment(&attached.model)?;
                let (ns, name) = weapons_reg?.projectile_model_reference_of(weapon)?;
                Some((
                    ns,
                    name,
                    catalog.get(ns, name).filter(|e| e.skel.pose.is_some())?,
                ))
            })
        else {
            continue;
        };
        let origin = entry.pose.translation.to_array();
        let (yaw, pitch, roll) = entry.pose.rotation.to_euler(EulerRot::ZYX);
        let angles = [pitch, yaw, roll].map(f32::to_degrees);
        let lighting_origin = missile_lighting_origin(origin);
        let model = anim.anim_dobj_scene_skels.shared(name, &proj.skel, 0);
        push_rigid_scene_submission(
            &mut anim.scene_submissions,
            entnum,
            origin,
            angles,
            lighting_origin,
            proj.skel.radius,
            vec![model],
            [0; 6],
        );
        anim.missile_occupancy.rows.push(OccupiedMissile {
            index: rows.len() + anim.missile_occupancy.rows.len(),
            entnum: Some(entnum),
            weapon: 0,
            ignited: false,
            origin,
            angles,
            name: name.to_owned(),
            namespace,
            lighting_origin,
            lighting_owner: ModelLightingOwner::ScriptModel(entry.id),
        });
    }
}

pub fn run_publish_missile_dobj_poses(anim: &mut crate::presentation_anim::RenderAnimState) {
    for row in &anim.missile_occupancy.rows {
        let Some(entnum) = row.entnum else { continue };
        let Some(dobj) = anim
            .prepared_model_materials
            .projectile_dobj(row.namespace, &row.name)
        else {
            continue;
        };
        let entity_world = rigid_world_from_local(row.origin, row.angles);
        let Ok(local) = xmodel_runtime::pose_dobj_with_controller(
            dobj,
            &xmodel_runtime::DObjPoseRequest::bind_pose(),
            Mat4::IDENTITY,
            |_, _, _| {},
        ) else {
            continue;
        };
        let _ = anim
            .host_dobj_pose_frame
            .publish(entnum, true, 0, entity_world, &local);
    }
}

pub fn run_pose_and_append_missiles(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    pose_missiles(scene, anim, assets);
    append_missile_draws(scene, anim, assets);
}

fn pose_missiles(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let product = &mut anim.missile_pose_product;
    product.rows.clear();
    let Some(catalog) = missile_pose_catalog(assets.models.map(|s| &s.projectiles)) else {
        return;
    };
    for row in &anim.missile_occupancy.rows {
        let slot = row
            .entnum
            .map(|e| rigid_scene_slot(&scene.host_gfx_scene.scene, e))
            .unwrap_or(RigidSceneSlot {
                hidden: false,
                skin_entries: &[],
            });
        let probe = (
            sim::world_graph::world_at(row.origin),
            slot.hidden,
            slot.skin_entries.len(),
        );
        if product.last_probe != Some(probe) {
            diag::info!(
                World,
                "missile pose: ent={:?} world={} hidden={} skin_entries={} origin={:?}",
                row.entnum,
                probe.0,
                probe.1,
                probe.2,
                row.origin
            );
            product.last_probe = Some(probe);
        }
        if slot.hidden {
            continue;
        }
        let Some(entry) = catalog.get(row.namespace, &row.name) else {
            continue;
        };
        let Some(dobj) = anim
            .prepared_model_materials
            .projectile_dobj(row.namespace, &row.name)
        else {
            continue;
        };
        let Some((surfaces, _)) = pose_rigid_bind_dobj(
            None,
            &[&entry.skel],
            &[],
            dobj,
            row.name.clone(),
            None,
            slot.skin_entries,
        ) else {
            continue;
        };
        product.rows.push(MissilePosed {
            index: row.index,
            entnum: row.entnum,
            origin: row.origin,
            angles: row.angles,
            name: row.name.clone(),
            namespace: row.namespace,
            lighting_origin: row.lighting_origin,
            lighting_owner: row.lighting_owner,
            surfaces,
        });
    }
}

fn append_missile_draws(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let plan = &mut anim.missile_draw_plan;
    let locals = &mut anim.missile_draw_locals;
    let product = &anim.missile_pose_product;
    let prepared = &anim.prepared_model_materials;
    let staging = &mut locals.staged;
    staging.clear_rebuild();
    locals.draws.clear();
    locals.owners.clear();
    let atlas_ok = missile_lighting_atlas(scene.model_lighting_atlas.as_ref(), None).is_some();
    let Some(catalog) = missile_pose_catalog(assets.models.map(|s| &s.projectiles))
        .filter(|_| atlas_ok && scene.world_present_facts.spawned)
    else {
        plan.publish_rebuild(staging, &mut locals.draws, &mut locals.owners);
        return;
    };
    let tess_catalog = std::sync::Arc::clone(scene.tess_materials.catalog());
    for row in &product.rows {
        let Some(entry) = catalog.get(row.namespace, &row.name) else {
            continue;
        };
        let materials: Vec<Option<SmodelPassMaterial>> = row
            .surfaces
            .iter()
            .map(|s| {
                prepared
                    .projectile_material(&tess_catalog, entry.material_index(s.surface_index)?)
                    .cloned()
            })
            .collect();
        if materials.iter().all(Option::is_none) {
            continue;
        }
        let pending_lighting = Some(request_rigid_lighting(
            scene,
            row.lighting_owner,
            row.lighting_origin,
            entry.skel.radius,
        ));
        let surfaces_idx = staging.append_surfaces(&row.surfaces, &materials);
        if surfaces_idx.is_empty() {
            continue;
        }
        let object_id = XMODEL_OBJECT_ID_MISSILE_BASE.saturating_add(row.index as u16);
        locals.owners.push(MissileOwnerDraw {
            object_id,
            model: row.name.as_str().into(),
        });
        RigidDrawMeta {
            world_from_local: rigid_world_from_local(row.origin, row.angles),
            pending_lighting,
            object_id,
            scene_entnum: row.entnum,
            caster_bound: rigid_caster_bound(row.origin, entry.skel.radius),
        }
        .push_surfaces(&mut locals.draws, surfaces_idx);
    }
    plan.publish_rebuild(staging, &mut locals.draws, &mut locals.owners);
}
