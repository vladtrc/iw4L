use glam::prelude::*;
use crate::scene::camera_state::SceneVisibility;

use crate::presentation_anim::anim::scene_submission::AnimDObjSceneSubmission;
use crate::presentation_anim::anim::xmodel_pose::PosedModelSurface;
use crate::presentation_anim::occupancy::script_model::pose_script_dobj_with_materials;
use crate::presentation_anim::{
    MissileDrawPlan, MissileOwnerDraw, XMODEL_OBJECT_ID_MISSILE_BASE, append_missile_surfaces,
    lighting_box_half,
};
use anim_iw4::DOBJ_RADIUS_PARENT_ROOT;
use crate::scene::{
    ModelLightingOwner, ModelLightingRequest, SmodelPassMaterial, WorldModelLightingAtlas,
    XModelSurfaceDraw, scene_quat_from_angles,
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

struct MissileSceneSlot<'a> {
    hidden: bool,
    skin_entries: &'a [dpvs_iw4::SceneEntSkinEntry],
}

fn missile_scene_slot(scene: &crate::scene::GfxScene, entnum: u32) -> MissileSceneSlot<'_> {
    MissileSceneSlot {
        hidden: scene.scene_ent_skips_draw(entnum),
        skin_entries: scene
            .scene_ent_skinned_surfs(entnum)
            .map(|surfs| surfs.entries.as_slice())
            .unwrap_or(&[]),
    }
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

pub fn run_occupy_missile_scene_ents(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    occupy_missile_scene_ents(scene, net, anim, assets);
}

pub fn run_pose_and_append_missiles(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    pose_missiles(scene, anim, assets);
    append_missile_draws(scene, anim, assets);
}

pub fn run_publish_missile_dobj_poses(anim: &mut crate::presentation_anim::RenderAnimState) {
    publish_missile_dobj_poses(anim);
}

pub fn missile_lighting_origin(origin: [f32; 3]) -> [f32; 3] {
    [origin[0], origin[1], origin[2] + MISSILE_LIGHTING_Z_OFS]
}

pub fn missile_pose_catalog(
    assets: Option<&assets::PreparedProjectileMeshes>,
) -> Option<&asset_model::ProjectileMeshCatalog> {
    assets
        .map(|prepared| &prepared.0)
        .filter(|catalog| !catalog.is_empty())
}

pub fn missile_lighting_atlas<'a>(
    atlas: Option<&'a WorldModelLightingAtlas>,
    scene_atlas: Option<&'a WorldModelLightingAtlas>,
) -> Option<&'a WorldModelLightingAtlas> {
    atlas.or(scene_atlas)
}

fn occupy_missile_scene_ents(
    scene: &crate::scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let level = Some(&net.client_level);
    let presented = Some(&net.presented);
    let cg_clock = Some(&net.frame_clock);
    let local = Some(&net.local_present_client);
    let slots = &net.centity_slots;
    let script_models = &scene.script_models;
    let weapons = assets.weapons.map(|t| &**t);
    let projectile_meshes = assets.models.map(|t| &**t);
    let occupancy = &mut anim.missile_occupancy;
    let scene_skels = &mut anim.anim_dobj_scene_skels;
    let scene_submissions = &mut anim.scene_submissions;

    occupancy.rows.clear();
    let Some(snapshot) = presented else {
        return;
    };
    let mut rows: Vec<_> = slots.iter_projectiles().collect();
    rows.sort_by_key(|(entity, _, identity, _)| {
        (identity.map_or(u16::MAX, |id| id.number()), *entity)
    });
    let at_time = cg_clock
        .filter(|clock| clock.started())
        .map(|clock| clock.time())
        .unwrap_or_else(|| snapshot.tick().map(sim::level_time_ms).unwrap_or(0));
    let at_time = snapshot.trajectory_time_ms(at_time);
    let bound = weapons.map(|weapons| weapons.bound());
    let weapons_reg = bound
        .as_ref()
        .map(|w| w.registry())
        .filter(|reg| !reg.is_empty());
    let catalog = missile_pose_catalog(projectile_meshes.map(|state| &state.projectiles));
    let Some(catalog) = catalog else {
        return;
    };
    let piloted = local
        .and_then(|local| {
            snapshot
                .snapshot()?
                .meta
                .for_client(local.0)?
                .remote_missile
        })
        .map(|link| link.projectile);
    for (index, (entity, motion, identity, runtime)) in rows.iter().enumerate() {
        let entnum = identity.map(|identity| identity.number());
        let authoritative = entnum.and_then(|number| snapshot.projectile(number));
        if entity_iw4::missile_nodraw(
            runtime.map_or(0, |runtime| runtime.next_state.e_flags),
            motion.launch_time,
            at_time,
        )
        .is_some()
        {
            continue;
        }
        if piloted.is_some() && authoritative.map(|p| p.id) == piloted {
            continue;
        }
        let Some((ns, name)) = weapons_reg.and_then(|reg| {
            reg.projectile_model_reference_of(assets::projectile_visual_donor(motion.weapon))
        }) else {
            continue;
        };
        let Some(entry) = catalog.get(ns, name) else {
            continue;
        };
        let Some(_pose) = entry.skel.pose.as_ref() else {
            continue;
        };
        let origin = match authoritative {
            Some(projectile) => snapshot.projectile_origin_at(projectile, at_time),
            None => motion.origin_at(at_time),
        };
        let angles = entity_iw4::evaluate_trajectory(&motion.apos, at_time);
        let lighting_origin = missile_lighting_origin(origin);
        let pose = crate::scene::place_simulation_pose(
            level
                .and_then(|level| level.content.atlas())
                .map(|atlas| &atlas.space),
            origin,
            angles,
        );
        let (origin, angles) = (pose.origin, pose.angles);
        let entnum = entnum.map(u32::from);
        if let Some(entnum) = entnum {
            scene_submissions.push(AnimDObjSceneSubmission {
                render_fx_flags: 0,
                has_tree: false,
                origin,
                lighting_origin,
                radius: entry.skel.radius,
                entnum,
                quat: Some(scene_quat_from_angles(angles)),
                occupy_model_n: 1,
                models: vec![scene_skels.shared(name, &entry.skel, 0)],
                hide_part_bits: [0; 6],
                store_skin: true,
            });
        }
        occupancy.rows.push(OccupiedMissile {
            index,
            entnum,
            weapon: motion.weapon,
            ignited: weapons_reg
                .and_then(|reg| reg.bind_published_row(motion.weapon).ok())
                .and_then(|weapon| weapon.event_facts())
                .is_none_or(|facts| {
                    at_time >= motion.spawn_time_ms.saturating_add(facts.ignition_delay_ms)
                }),
            origin,
            angles,
            name: name.to_owned(),
            namespace: ns,
            lighting_origin,
            lighting_owner: ModelLightingOwner::Missile(entity.to_bits()),
        });
    }
    for entry in script_models.iter() {
        let entity = entry.id;
        let owner = &entry.instance;
        let transform = &entry.pose;
        let visibility = &entry.visibility;
        if *visibility == SceneVisibility::Hidden {
            continue;
        }
        let Some(entnum) = owner.gentity_number.map(u32::from) else {
            continue;
        };
        let Some((namespace, name, entry)) = owner
            .dobj_state
            .composition
            .models
            .iter()
            .skip(1)
            .find_map(|attached| {
                let weapon = sim::weapon_model_attachment(&attached.model)?;
                let reg = weapons_reg?;
                let (ns, name) = reg.projectile_model_reference_of(weapon)?;
                Some((ns, name, catalog.get(ns, name)?))
            })
        else {
            continue;
        };
        if entry.skel.pose.is_none() {
            continue;
        }
        let origin = transform.translation.to_array();
        let (yaw, pitch, roll) = transform.rotation.to_euler(EulerRot::ZYX);
        let angles = [pitch, yaw, roll].map(f32::to_degrees);
        let lighting_origin = missile_lighting_origin(origin);
        scene_submissions.push(AnimDObjSceneSubmission {
            render_fx_flags: 0,
            has_tree: false,
            origin,
            lighting_origin,
            radius: entry.skel.radius,
            entnum,
            quat: Some(scene_quat_from_angles(angles)),
            occupy_model_n: 1,
            models: vec![scene_skels.shared(name, &entry.skel, 0)],
            hide_part_bits: [0; 6],
            store_skin: true,
        });
        let index = rows.len() + occupancy.rows.len();
        occupancy.rows.push(OccupiedMissile {
            index,
            entnum: Some(entnum),
            weapon: 0,
            ignited: false,
            origin,
            angles,
            name: name.to_owned(),
            namespace,
            lighting_origin,
            lighting_owner: ModelLightingOwner::ScriptModel(entity),
        });
    }
}

fn publish_missile_dobj_poses(anim: &mut crate::presentation_anim::RenderAnimState) {
    let occupancy = &anim.missile_occupancy;
    let prepared = &anim.prepared_model_materials;
    let dobj_poses = &mut anim.host_dobj_pose_frame;
    for row in &occupancy.rows {
        let Some(entnum) = row.entnum else {
            continue;
        };
        let Some(dobj) = prepared.projectile_dobj(row.namespace, &row.name) else {
            continue;
        };
        let entity_world = missile_world_from_local(row.origin, row.angles);
        let Ok(local) = xmodel_runtime::pose_dobj_with_controller(
            dobj,
            &xmodel_runtime::DObjPoseRequest::bind_pose(),
            Mat4::IDENTITY,
            |_, _, _| {},
        ) else {
            continue;
        };

        let _ = dobj_poses.publish(entnum, true, 0, entity_world, &local);
    }
}

fn pose_missiles(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let occupancy = &anim.missile_occupancy;
    let gfx = &scene.host_gfx_scene;
    let prepared = &anim.prepared_model_materials;
    let product = &mut anim.missile_pose_product;
    product.rows.clear();
    let catalog = missile_pose_catalog(assets.models.map(|state| &state.projectiles));
    let Some(catalog) = catalog else {
        return;
    };
    for row in &occupancy.rows {
        let slot = row
            .entnum
            .map(|entnum| missile_scene_slot(&gfx.scene, entnum))
            .unwrap_or(MissileSceneSlot {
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
        let Some(dobj) = prepared.projectile_dobj(row.namespace, &row.name) else {
            continue;
        };
        let dobj_state = xmodel_runtime::DObjSemanticState::bind_pose(row.name.clone(), 1, 1);
        let Ok(request) = dobj_state.resolve_request(|_| None) else {
            continue;
        };
        let Some((surfaces, _)) = pose_script_dobj_with_materials(
            None,
            &[&entry.skel],
            &[],
            dobj,
            &request,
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

#[derive(Default)]
pub(crate) struct MissileDrawLocals {
    staged: MissileDrawPlan,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<MissileOwnerDraw>,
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
    let catalog = missile_pose_catalog(assets.models.map(|state| &state.projectiles));
    let atlas_ref = missile_lighting_atlas(scene.model_lighting_atlas.as_ref(), None);
    let facts = &scene.world_present_facts;
    if catalog.is_none() || atlas_ref.is_none() || !facts.spawned {
        plan.publish_rebuild(staging, &mut locals.draws, &mut locals.owners);
        return;
    }
    let Some(catalog) = catalog else {
        unreachable!("required missile draw resources checked above");
    };
    let tess = &*scene.tess_materials;
    for row in &product.rows {
        let Some(entry) = catalog.get(row.namespace, &row.name) else {
            continue;
        };
        let materials: Vec<Option<SmodelPassMaterial>> = row
            .surfaces
            .iter()
            .map(|surface| {
                let authored = entry.material_index(surface.surface_index)?;
                prepared
                    .projectile_material(tess.catalog(), authored)
                    .cloned()
            })
            .collect();
        if materials.iter().all(Option::is_none) {
            continue;
        }
        let box_half = entry
            .skel
            .radius
            .and_then(|radius| lighting_box_half(&[radius], &[DOBJ_RADIUS_PARENT_ROOT]));
        let lookup_fallback = scene
            .dyn_atpoint_lookup
            .fallback(row.lighting_origin, box_half);
        let pending_lighting = Some(scene.model_lighting_requests.request(ModelLightingRequest {
            owner: row.lighting_owner,
            origin: row.lighting_origin,
            lookup_fallback,
            hero_lighting: false,
            less_frequent_lighting: false,
        }));
        let surfaces_idx = append_missile_surfaces(staging, &row.surfaces, &materials);
        if surfaces_idx.is_empty() {
            continue;
        }
        let object_id = XMODEL_OBJECT_ID_MISSILE_BASE.saturating_add(row.index as u16);
        locals.owners.push(MissileOwnerDraw {
            object_id,
            model: row.name.clone(),
        });
        let world_from_local = missile_world_from_local(row.origin, row.angles);
        let caster_bound = entry
            .skel
            .radius
            .map(|radius| crate::scene::XModelCasterBound {
                origin: row.origin,
                radius: radius.max(1.0),
            });
        for (surface, material) in surfaces_idx {
            locals.draws.push(XModelSurfaceDraw {
                surface,
                material,
                world_from_local,
                lighting_handle: 0,
                pending_lighting,
                colour_refusal: None,
                object_id,
                scene_light_index: 0,
                reflection_probe_index: 0,
                packed_lighting: None,
                is_scope: false,
                scene_entnum: row.entnum,
                body_client: None,
                caster_bound,
            });
        }
    }
    plan.publish_rebuild(staging, &mut locals.draws, &mut locals.owners);
}

pub(crate) fn missile_world_from_local(origin: [f32; 3], angles: [f32; 3]) -> Mat4 {
    let [pitch, yaw, roll] = angles;
    frame::pose::LocalPose {
        translation: Vec3::from_array(origin),
        rotation: Quat::from_euler(
            EulerRot::ZYX,
            yaw.to_radians(),
            pitch.to_radians(),
            roll.to_radians(),
        ),
        scale: Vec3::ONE,
    }
    .to_matrix()
}
