use frame::pose::LocalPose;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use glam::prelude::*;
use frame::ScopeApp;

use crate::anim::scene_submission::{AnimDObjSceneSkels, AnimDObjSceneSubmission, AnimSceneSubmit};
use crate::anim::xmodel_pose::PosedModelSurface;
use crate::occupancy::script_model::pose_script_dobj_with_materials;
use crate::{
    ItemAssetDraw, ItemAssetSurface, ItemDrawPlan, ItemOwnerDraw, XMODEL_OBJECT_ID_ITEM_BASE,
    append_item_surfaces, lighting_box_half, stamp_plan_geometry,
};
use anim_iw4::DOBJ_RADIUS_PARENT_ROOT;
use entity_iw4::{ET_ITEM, Trajectory, evaluate_trajectory};
use playerstate_iw4::PERK_SCAVENGER;
use render_scene::{
    HostGfxScene, ModelLightingOwner, ModelLightingRequest, ModelLightingRequests,
    SmodelPassMaterial, TessMaterials, WorldModelLightingAtlas, WorldPresentFacts,
    XModelSurfaceDraw, scene_quat_from_angles,
};

pub const ITEM_LIGHTING_Z_OFS: f32 = 4.0;

use crate::anim::world_weapon::ItemComposition;
pub(crate) use crate::anim::world_weapon::PreparedItemCompositions;

#[derive(Resource, Default)]
struct ItemOccupancy {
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

#[derive(Resource, Default)]
struct ItemPoseProduct {
    assets: Vec<ItemPosedAsset>,
    owners: Vec<ItemPosedOwner>,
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

fn item_scene_slot(scene: &render_scene::GfxScene, entnum: u32) -> ItemSceneSlot<'_> {
    ItemSceneSlot {
        hidden: scene.scene_ent_skips_draw(entnum),
        skin_entries: scene
            .scene_ent_skinned_surfs(entnum)
            .map(|surfs| surfs.entries.as_slice())
            .unwrap_or(&[]),
    }
}

pub fn register_item_systems(app: &mut App) {
    app.scoped::<ItemDrawPlan>(frame::MatchScope::Live)
        .scoped::<ItemOccupancy>(frame::MatchScope::Live)
        .scoped::<PreparedItemCompositions>(frame::MatchScope::Live)
        .scoped::<ItemPoseProduct>(frame::MatchScope::Live)
        .add_systems(
            Update,
            (occupy_item_scene_ents
                .in_set(frame::InMatch)
                .in_set(frame::RenderSet::Anim)
                .before(frame::WorkerCmdSet::DynamicModels)
                .in_set(render_scene::GfxSceneAdd)
                .in_set(AnimSceneSubmit))
            .in_set(frame::InMatch),
        )
        .add_systems(
            Update,
            ((
                pose_items.in_set(frame::InMatch),
                append_item_draws.in_set(frame::InMatch),
            )
                .chain()
                .after(frame::WorkerCmdSet::SceneVisibility)
                .before(frame::WorkerCmdSet::DynamicModels)
                .in_set(frame::WorkerCmdSet::ModelPose))
            .in_set(frame::InMatch),
        );
}

pub fn item_lighting_origin(origin: [f32; 3]) -> [f32; 3] {
    [origin[0], origin[1], origin[2] + ITEM_LIGHTING_Z_OFS]
}

fn item_weapon_index(index: i32) -> Option<u32> {
    u32::try_from(index).ok().filter(|&weapon| weapon != 0)
}

fn item_world_from_local(origin: [f32; 3], angles: [f32; 3]) -> Mat4 {
    let [pitch, yaw, roll] = angles;
    LocalPose(frame::pose::LocalPoseValue {
        translation: Vec3::from_array(origin),
        rotation: Quat::from_euler(
            EulerRot::ZYX,
            yaw.to_radians(),
            pitch.to_radians(),
            roll.to_radians(),
        ),
        scale: Vec3::ONE,
    })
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

#[derive(bevy_ecs::system::SystemParam)]
struct ItemSceneProducer<'w> {
    level: Option<Res<'w, net::ClientLevel>>,
    compositions: ResMut<'w, PreparedItemCompositions>,
    occupancy: ResMut<'w, ItemOccupancy>,
    scene_skels: ResMut<'w, AnimDObjSceneSkels>,
    scene_submissions: MessageWriter<'w, AnimDObjSceneSubmission>,
}

impl ItemSceneProducer<'_> {
    fn produce(
        &mut self,
        presented: Option<Res<net::PresentedSnapshot>>,
        local_client: Option<Res<net::LocalPresentClient>>,
        weapons: Option<Res<frame::FrameValue<assets::PreparedWeapons>>>,
        world_weapons: Option<Res<frame::FrameValue<assets::PreparedModelContent>>>,
        cg_clock: Option<Res<net::FrameClock>>,
    ) {
        self.occupancy.rows.clear();
        let (Some(weapons), Some(world)) = (
            weapons.as_deref(),
            world_weapons.as_deref().map(|state| &state.world_weapons),
        ) else {
            self.compositions.clear();
            return;
        };
        self.compositions.reset_for(weapons, world);
        let catalog = &world.0;

        let Some(presented_inner) = presented.as_deref() else {
            return;
        };
        let Some(snapshot) = presented_inner.snapshot() else {
            return;
        };
        let hide_scavenger =
            !local_has_scavenger_perk(Some(presented_inner), local_client.as_deref());
        let at_time = cg_clock
            .as_ref()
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
            let Ok(composition) =
                self.compositions
                    .prepare(weapons, world, handle, es.weapon_model)
            else {
                continue;
            };
            let Some(entry) = catalog.get_at(composition.model.order()) else {
                continue;
            };
            let mut models = vec![self.scene_skels.shared(&composition.name, &entry.skel, 0)];
            models.extend(composition.attachments.iter().filter_map(|index| {
                let attachment = catalog.get_at(index.order())?;
                Some(
                    self.scene_skels
                        .shared(attachment.skel.name.as_str(), &attachment.skel, 0),
                )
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
            let pose = render_scene::place_simulation_pose(
                self.level
                    .as_ref()
                    .and_then(|level| level.content.atlas())
                    .map(|atlas| &atlas.space),
                origin,
                angles,
            );
            let (origin, angles) = (pose.origin, pose.angles);
            let entnum = u32::try_from(es.number).unwrap_or(0);
            self.scene_submissions.write(AnimDObjSceneSubmission {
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
            self.occupancy.rows.push(OccupiedItem {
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
}

fn occupy_item_scene_ents(
    mut producer: ItemSceneProducer,
    presented: Option<Res<net::PresentedSnapshot>>,
    local_client: Option<Res<net::LocalPresentClient>>,
    weapons: Option<Res<frame::FrameValue<assets::PreparedWeapons>>>,
    world_weapons: Option<Res<frame::FrameValue<assets::PreparedModelContent>>>,
    cg_clock: Option<Res<net::FrameClock>>,
) {
    producer.produce(presented, local_client, weapons, world_weapons, cg_clock);
}

fn pose_items(
    occupancy: Res<ItemOccupancy>,
    weapons: Option<Res<frame::FrameValue<assets::PreparedWeapons>>>,
    world_weapons: Option<Res<frame::FrameValue<assets::PreparedModelContent>>>,
    gfx: Res<HostGfxScene>,
    mut product: ResMut<ItemPoseProduct>,
) {
    product.owners.clear();
    if weapons.as_ref().is_some_and(|weapons| weapons.is_changed())
        || world_weapons
            .as_ref()
            .is_some_and(|value| value.is_changed())
    {
        product.assets.clear();
    }
    let catalog = world_weapons
        .as_deref()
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
            .as_deref()
            .zip(world_weapons.as_deref().map(|state| &state.world_weapons))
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

#[derive(bevy_ecs::system::SystemParam)]
struct ItemDrawPublisher<'w, 's> {
    gfx: Res<'w, HostGfxScene>,
    plan: ResMut<'w, ItemDrawPlan>,
    lighting_requests: ResMut<'w, ModelLightingRequests>,
    atpoint: Res<'w, render_scene::DynAtPointLookup>,
    last_material_generation: Local<'s, Option<render_material::MaterialGenerationId>>,
    draws: Local<'s, Vec<XModelSurfaceDraw>>,
    owners: Local<'s, Vec<ItemOwnerDraw>>,
}

impl ItemDrawPublisher<'_, '_> {
    fn publish(
        mut self,
        product: Res<ItemPoseProduct>,
        world_weapons: Option<Res<frame::FrameValue<assets::PreparedModelContent>>>,
        atlas: Option<Res<WorldModelLightingAtlas>>,
        tess: Option<Res<TessMaterials>>,
        facts: Res<WorldPresentFacts>,
        model_materials: Res<crate::anim::model_materials::PreparedModelMaterials>,
    ) {
        self.draws.clear();
        self.owners.clear();
        let catalog = world_weapons
            .as_deref()
            .map(|state| &state.world_weapons)
            .map(|prepared| &prepared.0)
            .filter(|c| !c.is_empty());
        let atlas_ref = atlas.as_deref();
        if catalog.is_none() || atlas_ref.is_none() || !facts.spawned || tess.is_none() {
            let (revision, generation) = (self.plan.revision, self.plan.generation);
            *self.plan = ItemDrawPlan::default();
            self.plan.revision = revision;
            self.plan.generation = generation;
            self.plan.publish_no_rows();
            *self.last_material_generation = None;
            return;
        }
        let world_weapons_changed = world_weapons
            .as_ref()
            .is_some_and(|value| value.is_changed());
        let atlas_changed = atlas.as_ref().is_some_and(|value| value.is_changed());
        let tess_changed = tess.as_ref().is_some_and(|value| value.is_changed());
        let (Some(catalog), Some(_), Some(tess)) = (catalog, atlas_ref, tess.as_deref()) else {
            unreachable!("required item draw resources checked above");
        };
        let material_generation = tess.catalog().generation_id();
        let generation_changed = world_weapons_changed
            || atlas_changed
            || tess_changed
            || *self.last_material_generation != Some(material_generation);
        if generation_changed {
            let revision = self.plan.revision.wrapping_add(1);
            let generation = self.plan.generation.wrapping_add(1);
            *self.plan = ItemDrawPlan::default();
            self.plan.revision = revision;
            self.plan.generation = generation;
            self.plan.revisions.bump_admission();
            *self.last_material_generation = Some(material_generation);
        }
        for row in &product.owners {
            let posed = &product.assets[row.asset_index];
            let asset_index = if let Some(index) = self
                .plan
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
                        let entry = catalog
                            .get_at(posed.models.get(usize::from(surface.model))?.order())?;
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
                        &mut self.plan,
                        std::slice::from_ref(surface),
                        std::slice::from_ref(material),
                    ) {
                        surfaces.push(ItemAssetSurface {
                            surface: surface_id,
                            material: material_id,
                            part_bits,
                            model: surface.model,
                            lod_surface: crate::anim::xmodel_pose::lod_local_surface(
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
                let index = self.plan.assets.len();
                self.plan.assets.push(ItemAssetDraw {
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
            let lookup_fallback = self.atpoint.fallback(row.lighting_origin, box_half);
            let pending_lighting = Some(self.lighting_requests.request(ModelLightingRequest {
                owner: ModelLightingOwner::Item(row.entnum),
                origin: row.lighting_origin,
                lookup_fallback,
                hero_lighting: false,
                less_frequent_lighting: false,
            }));
            let object_id = XMODEL_OBJECT_ID_ITEM_BASE.saturating_add(row.index as u16);
            self.owners.push(ItemOwnerDraw {
                object_id,
                model: row.name.clone(),
            });
            let world_from_local = item_world_from_local(row.origin, row.angles);
            let caster_bound = entry
                .skel
                .radius
                .map(|radius| render_scene::XModelCasterBound {
                    origin: row.origin,
                    radius: radius.max(1.0),
                });
            let scene = item_scene_slot(&self.gfx.scene, row.entnum);
            if scene.hidden {
                continue;
            }
            for asset in &self.plan.assets[asset_index].surfaces {
                if !asset.visible(&row.hide_part_bits, scene.skin_entries) {
                    continue;
                }
                let (surface, material) = (asset.surface, asset.material);
                self.draws.push(XModelSurfaceDraw {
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
                let (e_type, present_gap): (i32, Option<&str>) =
                    (entity_iw4::ET_ITEM, Some("posed"));
                ctx.arg("e_type", i64::from(e_type));

                ctx.arg("present_gap", present_gap);
            });
        }
        if !self.draws.is_empty() {
            let topology = self.plan.rows.topology();
            let rev = self.plan.revision;
            self.plan.revision = stamp_plan_geometry(&mut self.plan.revisions, rev, topology);
        }
        self.plan
            .publish_frame_rows(&mut self.draws, &mut self.owners);
    }
}

fn append_item_draws(
    publisher: ItemDrawPublisher,
    product: Res<ItemPoseProduct>,
    world_weapons: Option<Res<frame::FrameValue<assets::PreparedModelContent>>>,
    atlas: Option<Res<WorldModelLightingAtlas>>,
    tess: Option<Res<TessMaterials>>,
    facts: Res<WorldPresentFacts>,
    model_materials: Res<crate::anim::model_materials::PreparedModelMaterials>,
) {
    publisher.publish(product, world_weapons, atlas, tess, facts, model_materials);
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
