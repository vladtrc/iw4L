use glam::prelude::*;

use crate::presentation_anim::anim::scene_submission::AnimDObjSceneSubmission;
use crate::presentation_anim::anim::xmodel_pose::PosedModelSurface;
use crate::presentation_anim::occupancy::script_model::pose_script_dobj_with_materials;
use crate::presentation_anim::{
    ItemAssetDraw, ItemAssetSurface, ItemDrawPlan, ItemOwnerDraw, XMODEL_OBJECT_ID_ITEM_BASE,
    append_item_surfaces, lighting_box_half, stamp_plan_geometry,
};
use anim_iw4::DOBJ_RADIUS_PARENT_ROOT;
use entity_iw4::{ET_ITEM, Trajectory, evaluate_trajectory};
use playerstate_iw4::PERK_SCAVENGER;
use crate::scene::{
    ModelLightingOwner, ModelLightingRequest, SmodelPassMaterial, XModelSurfaceDraw,
    scene_quat_from_angles,
};

pub const ITEM_LIGHTING_Z_OFS: f32 = 4.0;

use crate::presentation_anim::anim::world_weapon::ItemComposition;

#[derive(Default)]
pub(crate) struct ItemOccupancy {
    rows: Vec<OccupiedItem>,
}

struct OccupiedItem {
    index: usize,
    entnum: i32,
    origin: [f32; 3],
    angles: [f32; 3],
    composition: std::sync::Arc<ItemComposition>,
    lighting_origin: [f32; 3],
    hide_part_bits: [u32; anim_iw4::PartBits::WORDS],
}

#[derive(Default)]
pub(crate) struct ItemPoseProduct {
    assets: Vec<ItemPosedAsset>,
    owners: Vec<ItemPosedOwner>,
    last_weapons_rev: Option<u64>,
    last_models_rev: Option<u64>,
}

struct ItemPosedAsset {
    key: String,
    models: Vec<assets::WorldWeaponIndex>,
    surfaces: Vec<PosedModelSurface>,
}

struct ItemPosedOwner {
    asset_index: usize,
    index: usize,
    entnum: u32,
    origin: [f32; 3],
    angles: [f32; 3],
    name: String,
    model: assets::WorldWeaponIndex,
    lighting_origin: [f32; 3],
    hide_part_bits: [u32; anim_iw4::PartBits::WORDS],
    composition: std::sync::Arc<ItemComposition>,
}

struct ItemSceneSlot<'a> {
    hidden: bool,
    skin_entries: &'a [dpvs_iw4::SceneEntSkinEntry],
}

fn item_scene_slot(scene: &crate::scene::GfxScene, entnum: u32) -> ItemSceneSlot<'_> {
    ItemSceneSlot {
        hidden: scene.scene_ent_skips_draw(entnum),
        skin_entries: scene
            .scene_ent_skinned_surfs(entnum)
            .map(|surfs| surfs.entries.as_slice())
            .unwrap_or(&[]),
    }
}

pub fn run_occupy_item_scene_ents(
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    occupy_item_scene_ents(net, anim, assets);
}

pub fn run_pose_items(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    pose_items(scene, anim, assets);
}

pub fn run_append_item_draws(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    append_item_draws(scene, anim, assets);
}

pub fn item_lighting_origin(origin: [f32; 3]) -> [f32; 3] {
    [origin[0], origin[1], origin[2] + ITEM_LIGHTING_Z_OFS]
}

fn item_weapon_index(index: i32) -> Option<u32> {
    u32::try_from(index).ok().filter(|&weapon| weapon != 0)
}

fn item_world_from_local(origin: [f32; 3], angles: [f32; 3]) -> Mat4 {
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

fn local_has_scavenger_perk(
    presented: Option<&net::PresentedSnapshot>,
    local: Option<&net::LocalPresentClient>,
) -> bool {
    let Some(id) = local else {
        return false;
    };
    presented
        .and_then(|p| p.player(id.0))
        .is_some_and(|ps| (ps.perks[0] & PERK_SCAVENGER) != 0)
}

fn occupy_item_scene_ents(
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let level = Some(&net.client_level);
    let presented = Some(&net.presented);
    let local_client = Some(&net.local_present_client);
    let cg_clock = Some(&net.frame_clock);
    let weapons = assets.weapons.map(|t| &**t);
    let world_weapons = assets.models.map(|t| &**t);
    let compositions = &mut anim.prepared_item_compositions;
    let occupancy = &mut anim.item_occupancy;
    let scene_skels = &mut anim.anim_dobj_scene_skels;
    let scene_submissions = &mut anim.scene_submissions;

    occupancy.rows.clear();
    let (Some(weapons), Some(world)) = (weapons, world_weapons.map(|state| &state.world_weapons))
    else {
        compositions.clear();
        return;
    };
    compositions.reset_for(weapons, world);
    let catalog = &world.0;

    let Some(presented_inner) = presented else {
        return;
    };
    let Some(snapshot) = presented_inner.snapshot() else {
        return;
    };
    let hide_scavenger = !local_has_scavenger_perk(Some(presented_inner), local_client);
    let at_time = cg_clock
        .filter(|clock| clock.started())
        .map(|clock| clock.time())
        .unwrap_or_else(|| sim::level_time_ms(snapshot.tick));
    let items: Vec<_> = snapshot
        .meta
        .entities
        .iter()
        .filter(|es| es.e_type == ET_ITEM)
        .collect();
    if catalog.is_empty() {
        return;
    }

    for (index, es) in items.iter().enumerate() {
        let Some(weapon) = item_weapon_index(es.index) else {
            continue;
        };
        if es.e_flags & 0x20 != 0 {
            continue;
        }
        let Some(metadata) = snapshot
            .meta
            .item_ammo
            .iter()
            .find(|row| row.entnum == es.number)
        else {
            continue;
        };
        if hide_scavenger && metadata.scavenger != 0 {
            continue;
        }
        let Some(handle) = weapons.bound().row(weapon).map(|weapon| weapon.handle()) else {
            continue;
        };
        let Ok(composition) = compositions.prepare(weapons, world, handle, es.weapon_model) else {
            continue;
        };
        let Some(entry) = catalog.get_at(composition.model.order()) else {
            continue;
        };
        let mut models = vec![scene_skels.shared(&composition.name, &entry.skel, 0)];
        models.extend(composition.attachments.iter().filter_map(|index| {
            let attachment = catalog.get_at(index.order())?;
            Some(scene_skels.shared(attachment.skel.name.as_str(), &attachment.skel, 0))
        }));
        let origin = evaluate_origin(es, at_time);
        let apos = Trajectory {
            tr_time: es.apos_tr_time,
            tr_type: es.apos_tr_type,
            tr_duration: es.apos_tr_duration,
            tr_delta: es.apos_tr_delta,
            tr_base: es.apos_tr_base,
        };
        let angles = evaluate_trajectory(&apos, at_time);
        let lighting_origin = item_lighting_origin(origin);
        let pose = crate::scene::place_simulation_pose(
            level
                .and_then(|level| level.content.atlas())
                .map(|atlas| &atlas.space),
            origin,
            angles,
        );
        let (origin, angles) = (pose.origin, pose.angles);
        let entnum = u32::try_from(es.number).unwrap_or(0);
        scene_submissions.push(AnimDObjSceneSubmission {
            render_fx_flags: 0,
            has_tree: false,
            origin,
            lighting_origin,
            radius: entry.skel.radius,
            entnum,
            quat: Some(scene_quat_from_angles(angles)),
            occupy_model_n: u8::try_from(models.len()).unwrap_or(u8::MAX),
            models,
            hide_part_bits: metadata.hide_part_bits,
            store_skin: true,
        });
        occupancy.rows.push(OccupiedItem {
            index,
            entnum: es.number,
            origin,
            angles,
            composition,
            lighting_origin,
            hide_part_bits: metadata.hide_part_bits,
        });
    }
}

fn pose_items(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let occupancy = &anim.item_occupancy;
    let gfx = &scene.host_gfx_scene;
    let product = &mut anim.item_pose_product;
    let weapons_rev = assets.weapons.map(frame::Tracked::rev);
    let models_rev = assets.models.map(frame::Tracked::rev);
    product.owners.clear();
    if weapons_rev != product.last_weapons_rev || models_rev != product.last_models_rev {
        product.last_weapons_rev = weapons_rev;
        product.last_models_rev = models_rev;
        product.assets.clear();
    }
    let weapons = assets.weapons.map(|t| &**t);
    let world_weapons = assets.models.map(|t| &**t);
    let catalog = world_weapons
        .map(|state| &state.world_weapons)
        .map(|prepared| &prepared.0)
        .filter(|c| !c.is_empty());
    let Some(catalog) = catalog else {
        product.assets.clear();
        return;
    };
    for row in &occupancy.rows {
        let entnum = u32::try_from(row.entnum).unwrap_or(0);
        let slot = item_scene_slot(&gfx.scene, entnum);
        if slot.hidden {
            continue;
        }
        let composition = &row.composition;
        if weapons
            .zip(world_weapons.map(|state| &state.world_weapons))
            .is_none_or(|(w, c)| !composition.owned_by(w, c))
        {
            continue;
        }
        let asset_index = if let Some(index) = product
            .assets
            .iter()
            .position(|asset| asset.key == composition.key)
        {
            index
        } else {
            let mut skels = Vec::with_capacity(1 + composition.attachments.len());
            let mut model_indices = Vec::with_capacity(1 + composition.attachments.len());
            for index in std::iter::once(&composition.model).chain(&composition.attachments) {
                let Some(entry) = catalog.get_at(index.order()) else {
                    break;
                };
                skels.push(&*entry.skel);
                model_indices.push(*index);
            }
            if skels.len() != 1 + composition.attachments.len() {
                continue;
            }
            let dobj = &composition.dobj;
            let dobj_state =
                xmodel_runtime::DObjSemanticState::bind_pose(composition.name.clone(), 1, 1);
            let Ok(request) = dobj_state.resolve_request(|_| None) else {
                continue;
            };
            let Some((surfaces, _)) =
                pose_script_dobj_with_materials(None, &skels, &[], dobj, &request, None, &[])
            else {
                continue;
            };
            let index = product.assets.len();
            product.assets.push(ItemPosedAsset {
                key: composition.key.clone(),
                models: model_indices,
                surfaces,
            });
            index
        };
        product.owners.push(ItemPosedOwner {
            asset_index,
            index: row.index,
            entnum,
            origin: row.origin,
            angles: row.angles,
            name: composition.name.clone(),
            model: composition.model,
            lighting_origin: row.lighting_origin,
            hide_part_bits: row.hide_part_bits,
            composition: std::sync::Arc::clone(composition),
        });
    }
}

#[derive(Default)]
pub(crate) struct ItemDrawLocals {
    last_models_rev: Option<u64>,
    last_atlas: Option<crate::scene::TextureHandle>,
    last_tess_rev: Option<u64>,
    last_material_generation: Option<render_material::MaterialGenerationId>,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<ItemOwnerDraw>,
}

fn append_item_draws(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let plan = &mut anim.item_draw_plan;
    let locals = &mut anim.item_draw_locals;
    let product = &anim.item_pose_product;
    let model_materials = &anim.prepared_model_materials;
    locals.draws.clear();
    locals.owners.clear();
    let catalog = assets
        .models
        .map(|state| &state.world_weapons)
        .map(|prepared| &prepared.0)
        .filter(|c| !c.is_empty());
    let atlas_ref = scene.model_lighting_atlas.as_ref();
    let facts = &scene.world_present_facts;
    if catalog.is_none() || atlas_ref.is_none() || !facts.spawned {
        let (revision, generation) = (plan.revision, plan.generation);
        *plan = ItemDrawPlan::default();
        plan.revision = revision;
        plan.generation = generation;
        plan.publish_no_rows();
        locals.last_material_generation = None;
        return;
    }
    let models_rev = assets.models.map(frame::Tracked::rev);
    let atlas_id = atlas_ref.map(|a| a.image.clone());
    let tess_rev = Some(scene.tess_materials.rev());
    let world_weapons_changed = locals.last_models_rev != models_rev;
    let atlas_changed = locals.last_atlas != atlas_id;
    let tess_changed = locals.last_tess_rev != tess_rev;
    locals.last_models_rev = models_rev;
    locals.last_atlas = atlas_id;
    locals.last_tess_rev = tess_rev;
    let Some(catalog) = catalog else {
        unreachable!("required item draw resources checked above");
    };
    let tess = &*scene.tess_materials;
    let material_generation = tess.catalog().generation_id();
    let generation_changed = world_weapons_changed
        || atlas_changed
        || tess_changed
        || locals.last_material_generation != Some(material_generation);
    if generation_changed {
        let revision = plan.revision.wrapping_add(1);
        let generation = plan.generation.wrapping_add(1);
        *plan = ItemDrawPlan::default();
        plan.revision = revision;
        plan.generation = generation;
        plan.revisions.bump_admission();
        locals.last_material_generation = Some(material_generation);
    }
    for row in &product.owners {
        let posed = &product.assets[row.asset_index];
        let asset_index = if let Some(index) = plan
            .assets
            .iter()
            .position(|asset| asset.model == posed.key)
        {
            index
        } else {
            let materials: Vec<Option<SmodelPassMaterial>> = posed
                .surfaces
                .iter()
                .map(|surface| {
                    let entry =
                        catalog.get_at(posed.models.get(usize::from(surface.model))?.order())?;
                    if !entry.material_edges.get(surface.surface_index)?.is_bound() {
                        return None;
                    }
                    let key = entry.material_keys.get(surface.surface_index)?.as_ref()?;
                    model_materials.material(tess.catalog(), key).cloned()
                })
                .collect();
            if materials.iter().all(Option::is_none) {
                continue;
            }
            let mut surfaces = Vec::new();
            for (surface, material) in posed.surfaces.iter().zip(&materials) {
                let model = usize::from(surface.model);
                let Some(entry) = posed
                    .models
                    .get(model)
                    .and_then(|index| catalog.get_at(index.order()))
                else {
                    continue;
                };
                let Some(slot) = row.composition.dobj.models.get(model) else {
                    continue;
                };
                let Some(bits) = entry.skel.surface_part_bits.get(surface.surface_index) else {
                    continue;
                };
                let mut part_bits = [0; anim_iw4::PartBits::WORDS];
                anim_iw4::or_shift_part_bits(&mut part_bits, *bits, slot.base as u32);
                for (surface_id, material_id) in append_item_surfaces(
                    plan,
                    std::slice::from_ref(surface),
                    std::slice::from_ref(material),
                ) {
                    surfaces.push(ItemAssetSurface {
                        surface: surface_id,
                        material: material_id,
                        part_bits,
                        model: surface.model,
                        lod_surface: crate::presentation_anim::anim::xmodel_pose::lod_local_surface(
                            &entry.skel,
                            0,
                            surface.surface_index,
                        ) as u16,
                    });
                }
            }
            if surfaces.is_empty() {
                continue;
            }
            let index = plan.assets.len();
            plan.assets.push(ItemAssetDraw {
                model: posed.key.clone(),
                surfaces,
            });
            index
        };
        let Some(entry) = catalog.get_at(row.model.order()) else {
            continue;
        };
        let box_half = entry
            .skel
            .radius
            .and_then(|radius| lighting_box_half(&[radius], &[DOBJ_RADIUS_PARENT_ROOT]));
        let lookup_fallback = scene
            .dyn_atpoint_lookup
            .fallback(row.lighting_origin, box_half);
        let pending_lighting = Some(scene.model_lighting_requests.request(ModelLightingRequest {
            owner: ModelLightingOwner::Item(row.entnum),
            origin: row.lighting_origin,
            lookup_fallback,
            hero_lighting: false,
            less_frequent_lighting: false,
        }));
        let object_id = XMODEL_OBJECT_ID_ITEM_BASE.saturating_add(row.index as u16);
        locals.owners.push(ItemOwnerDraw {
            object_id,
            model: row.name.clone(),
        });
        let world_from_local = item_world_from_local(row.origin, row.angles);
        let caster_bound = entry
            .skel
            .radius
            .map(|radius| crate::scene::XModelCasterBound {
                origin: row.origin,
                radius: radius.max(1.0),
            });
        let gfx_slot = item_scene_slot(&scene.host_gfx_scene.scene, row.entnum);
        if gfx_slot.hidden {
            continue;
        }
        for asset in &plan.assets[asset_index].surfaces {
            if !asset.visible(&row.hide_part_bits, gfx_slot.skin_entries) {
                continue;
            }
            let (surface, material) = (asset.surface, asset.material);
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
                scene_entnum: Some(row.entnum),
                body_client: None,
                caster_bound,
            });
        }
        perf::instant!("item", "iw4l.sim", |ctx| {
            let (e_type, present_gap): (i32, Option<&str>) = (entity_iw4::ET_ITEM, Some("posed"));
            ctx.arg("e_type", i64::from(e_type));

            ctx.arg("present_gap", present_gap);
        });
    }
    if !locals.draws.is_empty() {
        let topology = plan.rows.topology();
        let rev = plan.revision;
        plan.revision = stamp_plan_geometry(&mut plan.revisions, rev, topology);
    }
    plan.publish_frame_rows(&mut locals.draws, &mut locals.owners);
}

fn evaluate_origin(es: &entity_iw4::EntityState, at_time: i32) -> [f32; 3] {
    let traj = Trajectory {
        tr_time: es.tr_time,
        tr_type: es.tr_type,
        tr_duration: es.tr_duration,
        tr_delta: es.tr_delta,
        tr_base: es.tr_base,
    };
    evaluate_trajectory(&traj, at_time)
}
