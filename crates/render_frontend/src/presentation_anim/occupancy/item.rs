use glam::prelude::*;

use crate::presentation_anim::anim::scene_submission::{
    AnimDObjSceneModel, AnimDObjSceneSubmission,
};
use crate::presentation_anim::anim::world_weapon::ItemComposition;
use crate::presentation_anim::anim::xmodel_pose::PosedModelSurface;
use crate::presentation_anim::occupancy::script_model::{
    DObjLodView, pose_script_dobj_with_materials,
};
use crate::presentation_anim::{
    ItemAssetDraw, ItemAssetSurface, ItemOwnerDraw, RigidModelDrawPlan, RigidModelOwnerDraw,
    XMODEL_OBJECT_ID_ITEM_BASE, lighting_box_half, stamp_plan_geometry,
};
use crate::scene::{
    ModelLightingOwner, ModelLightingRequest, SmodelPassMaterial, XModelCasterBound,
    XModelSurfaceDraw, scene_quat_from_angles,
};
use anim_iw4::DOBJ_RADIUS_PARENT_ROOT;
use entity_iw4::{ET_ITEM, Trajectory, evaluate_trajectory};
use playerstate_iw4::PERK_SCAVENGER;

pub const ITEM_LIGHTING_Z_OFS: f32 = 4.0;

// --- Shared rigid occupancy / pose / draw helpers (used by item, missile, dyn_ent) ---

pub(super) struct RigidSceneSlot<'a> {
    pub hidden: bool,
    pub skin_entries: &'a [dpvs_iw4::SceneEntSkinEntry],
}

pub(super) fn rigid_scene_slot(scene: &crate::scene::GfxScene, entnum: u32) -> RigidSceneSlot<'_> {
    RigidSceneSlot {
        hidden: scene.scene_ent_skips_draw(entnum),
        skin_entries: scene
            .scene_ent_skinned_surfs(entnum)
            .map_or(&[], |surfs| surfs.entries.as_slice()),
    }
}

pub(super) fn rigid_world_from_local(origin: [f32; 3], angles: [f32; 3]) -> Mat4 {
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

pub(super) fn push_rigid_scene_submission(
    submissions: &mut Vec<AnimDObjSceneSubmission>,
    entnum: u32,
    origin: [f32; 3],
    angles: [f32; 3],
    lighting_origin: [f32; 3],
    radius: Option<f32>,
    models: Vec<AnimDObjSceneModel>,
    hide_part_bits: [u32; anim_iw4::PartBits::WORDS],
) {
    submissions.push(AnimDObjSceneSubmission {
        render_fx_flags: 0,
        has_tree: false,
        origin,
        lighting_origin,
        radius,
        entnum,
        quat: Some(scene_quat_from_angles(angles)),
        occupy_model_n: u8::try_from(models.len()).unwrap_or(u8::MAX),
        models,
        hide_part_bits,
        store_skin: true,
    });
}

pub(super) fn pose_rigid_bind_dobj(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    skels: &[&asset_model::ModelSkel],
    model_names: &[&str],
    dobj: &xmodel_runtime::DObj,
    bind_name: String,
    lod_view: Option<DObjLodView<'_>>,
    skin_entries: &[dpvs_iw4::SceneEntSkinEntry],
) -> Option<(Vec<PosedModelSurface>, Vec<Option<assets::MaterialIndex>>)> {
    let request = xmodel_runtime::DObjSemanticState::bind_pose(bind_name, 1, 1)
        .resolve_request(|_| None)
        .ok()?;
    pose_script_dobj_with_materials(
        catalog,
        skels,
        model_names,
        dobj,
        &request,
        lod_view,
        skin_entries,
    )
}

#[derive(Default)]
pub(super) struct RigidDrawCacheKey {
    last_catalog_rev: Option<u64>,
    last_atlas: Option<crate::scene::TextureHandle>,
    last_tess_rev: Option<u64>,
    last_material_generation: Option<asset_material::runtime::MaterialGenerationId>,
}

impl RigidDrawCacheKey {
    pub(super) fn clear(&mut self) {
        self.last_material_generation = None;
    }

    pub(super) fn check_reset(
        &mut self,
        catalog_rev: Option<u64>,
        atlas: Option<&crate::scene::WorldModelLightingAtlas>,
        tess: &frame::Tracked<crate::scene::TessMaterials>,
    ) -> bool {
        let (atlas_id, tess_rev, mat_gen) = (
            atlas.map(|a| a.image.clone()),
            Some(tess.rev()),
            tess.catalog().generation_id(),
        );
        let changed = self.last_catalog_rev != catalog_rev
            || self.last_atlas != atlas_id
            || self.last_tess_rev != tess_rev
            || self.last_material_generation != Some(mat_gen);
        (self.last_catalog_rev, self.last_atlas, self.last_tess_rev) =
            (catalog_rev, atlas_id, tess_rev);
        if changed {
            self.last_material_generation = Some(mat_gen);
        }
        changed
    }
}

pub(super) fn request_rigid_lighting(
    scene: &mut crate::scene::RenderSceneState,
    owner: ModelLightingOwner,
    origin: [f32; 3],
    radius: Option<f32>,
) -> ModelLightingRequest {
    let box_half = radius.and_then(|r| lighting_box_half(&[r], &[DOBJ_RADIUS_PARENT_ROOT]));
    let lookup_fallback = scene.dyn_atpoint_lookup.fallback(origin, box_half);
    scene.model_lighting_requests.request(ModelLightingRequest {
        owner,
        origin,
        lookup_fallback,
        hero_lighting: false,
        less_frequent_lighting: false,
    })
}

pub(super) fn rigid_caster_bound(
    origin: [f32; 3],
    radius: Option<f32>,
) -> Option<XModelCasterBound> {
    radius.map(|r| XModelCasterBound {
        origin,
        radius: r.max(1.0),
    })
}

pub(super) struct RigidDrawMeta {
    pub world_from_local: Mat4,
    pub pending_lighting: Option<ModelLightingRequest>,
    pub object_id: u16,
    pub scene_entnum: Option<u32>,
    pub caster_bound: Option<XModelCasterBound>,
}

impl RigidDrawMeta {
    pub(super) fn push_surfaces(
        &self,
        dst: &mut Vec<XModelSurfaceDraw>,
        surfaces: impl IntoIterator<Item = (u32, u32)>,
    ) {
        for (surface, material) in surfaces {
            dst.push(XModelSurfaceDraw {
                surface,
                material,
                world_from_local: self.world_from_local,
                lighting_handle: 0,
                pending_lighting: self.pending_lighting,
                object_id: self.object_id,
                scene_light_index: 0,
                reflection_probe_index: 0,
                packed_lighting: None,
                is_scope: false,
                scene_entnum: self.scene_entnum,
                body_client: None,
                caster_bound: self.caster_bound,
            });
        }
    }
}

pub(super) fn finish_rigid_frame_rows<A>(
    plan: &mut RigidModelDrawPlan<A>,
    draws: &mut Vec<XModelSurfaceDraw>,
    owners: &mut Vec<RigidModelOwnerDraw>,
) {
    if !draws.is_empty() {
        let topology = plan.rows.topology();
        plan.revision = stamp_plan_geometry(&mut plan.revisions, plan.revision, topology);
    }
    plan.publish_frame_rows(draws, owners);
}

// --- Item occupancy, pose, and draw ---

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

#[derive(Default)]
pub(crate) struct ItemDrawLocals {
    cache: RigidDrawCacheKey,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<ItemOwnerDraw>,
}

pub fn item_lighting_origin(origin: [f32; 3]) -> [f32; 3] {
    [origin[0], origin[1], origin[2] + ITEM_LIGHTING_Z_OFS]
}

pub fn run_occupy_item_scene_ents(
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    anim.item_occupancy.rows.clear();
    let (Some(weapons), Some(world)) = (
        assets.weapons.map(|t| &**t),
        assets.models.map(|t| &t.world_weapons),
    ) else {
        anim.prepared_item_compositions.clear();
        return;
    };
    anim.prepared_item_compositions.reset_for(weapons, world);
    let catalog = &world.0;
    let Some(snapshot) = net.presented.snapshot().filter(|_| !catalog.is_empty()) else {
        return;
    };
    let hide_scavenger = !net
        .presented
        .player(net.local_present_client.0)
        .is_some_and(|ps| (ps.perks[0] & PERK_SCAVENGER) != 0);
    let at_time = if net.frame_clock.started() {
        net.frame_clock.time()
    } else {
        sim::level_time_ms(snapshot.tick)
    };
    let space = net.client_level.content.atlas().map(|atlas| &atlas.space);

    for (index, es) in snapshot
        .meta
        .entities
        .iter()
        .filter(|es| es.e_type == ET_ITEM)
        .enumerate()
    {
        let Some(weapon) = u32::try_from(es.index).ok().filter(|&w| w != 0) else {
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
        let Some(handle) = weapons.bound().row(weapon).map(|w| w.handle()) else {
            continue;
        };
        let Ok(composition) =
            anim.prepared_item_compositions
                .prepare(weapons, world, handle, es.weapon_model)
        else {
            continue;
        };
        let Some(entry) = catalog.get_at(composition.model.order()) else {
            continue;
        };
        let mut models = vec![
            anim.anim_dobj_scene_skels
                .shared(&composition.name, &entry.skel, 0),
        ];
        models.extend(composition.attachments.iter().filter_map(|i| {
            let att = catalog.get_at(i.order())?;
            Some(
                anim.anim_dobj_scene_skels
                    .shared(att.skel.name.as_str(), &att.skel, 0),
            )
        }));
        let origin = evaluate_trajectory(
            &Trajectory {
                tr_time: es.tr_time,
                tr_type: es.tr_type,
                tr_duration: es.tr_duration,
                tr_delta: es.tr_delta,
                tr_base: es.tr_base,
            },
            at_time,
        );
        let angles = evaluate_trajectory(
            &Trajectory {
                tr_time: es.apos_tr_time,
                tr_type: es.apos_tr_type,
                tr_duration: es.apos_tr_duration,
                tr_delta: es.apos_tr_delta,
                tr_base: es.apos_tr_base,
            },
            at_time,
        );
        let lighting_origin = item_lighting_origin(origin);
        let pose = crate::scene::place_simulation_pose(space, origin, angles);
        let entnum = u32::try_from(es.number).unwrap_or(0);
        push_rigid_scene_submission(
            &mut anim.scene_submissions,
            entnum,
            pose.origin,
            pose.angles,
            lighting_origin,
            entry.skel.radius,
            models,
            metadata.hide_part_bits,
        );
        anim.item_occupancy.rows.push(OccupiedItem {
            index,
            entnum: es.number,
            origin: pose.origin,
            angles: pose.angles,
            composition,
            lighting_origin,
            hide_part_bits: metadata.hide_part_bits,
        });
    }
}

pub fn run_pose_items(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let product = &mut anim.item_pose_product;
    let (weapons_rev, models_rev) = (
        assets.weapons.map(frame::Tracked::rev),
        assets.models.map(frame::Tracked::rev),
    );
    product.owners.clear();
    if weapons_rev != product.last_weapons_rev || models_rev != product.last_models_rev {
        (product.last_weapons_rev, product.last_models_rev) = (weapons_rev, models_rev);
        product.assets.clear();
    }
    let (weapons, world) = (
        assets.weapons.map(|t| &**t),
        assets.models.map(|t| &t.world_weapons),
    );
    let Some(catalog) = world.map(|p| &p.0).filter(|c| !c.is_empty()) else {
        product.assets.clear();
        return;
    };
    for row in &anim.item_occupancy.rows {
        let entnum = u32::try_from(row.entnum).unwrap_or(0);
        if rigid_scene_slot(&scene.host_gfx_scene.scene, entnum).hidden {
            continue;
        }
        let composition = &row.composition;
        if weapons
            .zip(world)
            .is_none_or(|(w, c)| !composition.owned_by(w, c))
        {
            continue;
        }
        let asset_index =
            if let Some(index) = product.assets.iter().position(|a| a.key == composition.key) {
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
                let Some((surfaces, _)) = pose_rigid_bind_dobj(
                    None,
                    &skels,
                    &[],
                    &composition.dobj,
                    composition.name.clone(),
                    None,
                    &[],
                ) else {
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

pub fn run_append_item_draws(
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
    let Some(catalog) = assets.models.map(|s| &s.world_weapons.0).filter(|c| {
        !c.is_empty() && scene.model_lighting_atlas.is_some() && scene.world_present_facts.spawned
    }) else {
        plan.reset_keeping_revisions(false);
        plan.publish_no_rows();
        locals.cache.clear();
        return;
    };
    if locals.cache.check_reset(
        assets.models.map(frame::Tracked::rev),
        scene.model_lighting_atlas.as_ref(),
        &scene.tess_materials,
    ) {
        plan.reset_keeping_revisions(true);
    }
    let tess_catalog = std::sync::Arc::clone(scene.tess_materials.catalog());
    for row in &product.owners {
        let posed = &product.assets[row.asset_index];
        let asset_index = if let Some(index) = plan.assets.iter().position(|a| a.model == posed.key)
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
                    model_materials.material(&tess_catalog, key).cloned()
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
                    .and_then(|i| catalog.get_at(i.order()))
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
                for (surface_id, material_id) in plan.append_surfaces(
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
        let pending_lighting = Some(request_rigid_lighting(
            scene,
            ModelLightingOwner::Item(row.entnum),
            row.lighting_origin,
            entry.skel.radius,
        ));
        let object_id = XMODEL_OBJECT_ID_ITEM_BASE.saturating_add(row.index as u16);
        locals.owners.push(ItemOwnerDraw {
            object_id,
            model: row.name.as_str().into(),
        });
        let gfx_slot = rigid_scene_slot(&scene.host_gfx_scene.scene, row.entnum);
        if gfx_slot.hidden {
            continue;
        }
        RigidDrawMeta {
            world_from_local: rigid_world_from_local(row.origin, row.angles),
            pending_lighting,
            object_id,
            scene_entnum: Some(row.entnum),
            caster_bound: rigid_caster_bound(row.origin, entry.skel.radius),
        }
        .push_surfaces(
            &mut locals.draws,
            plan.assets[asset_index]
                .surfaces
                .iter()
                .filter(|a| a.visible(&row.hide_part_bits, gfx_slot.skin_entries))
                .map(|a| (a.surface, a.material)),
        );
        perf::instant!("item", "iw4l.sim", |ctx| {
            let (e_type, present_gap): (i32, Option<&str>) = (entity_iw4::ET_ITEM, Some("posed"));
            ctx.arg("e_type", i64::from(e_type));
            ctx.arg("present_gap", present_gap);
        });
    }
    finish_rigid_frame_rows(plan, &mut locals.draws, &mut locals.owners);
}
