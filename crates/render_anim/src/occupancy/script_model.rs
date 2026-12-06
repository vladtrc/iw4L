use frame::pose::LocalPose;
use render_scene::camera_state::SceneVisibility;
mod gaze;
pub(crate) mod gpu_skin;
use std::collections::{HashMap, HashSet};

use glam::prelude::*;

use crate::anim::scene_submission::{AnimDObjSceneModel, AnimDObjSceneSubmission};
use crate::anim::xmodel_pose::{
    PosedModelSurface, lod_local_surface, skin_model_filtered, stream_lod_surface_rigid,
};
use crate::occupancy::dyn_ent::{fpv_frustum_planes, sphere_behind_frustum};
use crate::{
    ScriptModelOwnerDraw, append_script_model_asset, finish_script_model_draw_plan,
    retain_script_model_assets,
};
use render_frame::RenderFocusFrame;
use render_scene::{LodRampArgs, XModelColourRefusal, XModelSurfaceDraw, smodel_camera_lod};
use render_scene::{ModelLightingOwner, ModelLightingRequest};
use render_scene::{
    WorldScriptModelHandle, WorldScriptModelInstance, WorldScriptModelStore,
};

type CollectPresentedModelsOutput<'a> = Option<(
    Vec<(
        &'a xmodel_runtime::ModelPoseSrc,
        Option<xmodel_runtime::Attach>,
    )>,
    Vec<&'a asset_model::ModelSkel>,
)>;

#[derive(Default)]
pub(crate) struct ScriptModelDobjs {
    by_id: HashMap<u32, PersistentScriptDobj>,
    mover_pose: HashMap<u32, ScriptMoverCentitySample>,
}

struct PersistentScriptDobj {
    dobj: std::sync::Arc<xmodel_runtime::DObj>,
    reuse_key: xmodel_runtime::DObjReuseKey,
    gaze: Option<gaze::ClientGaze>,
    last_asset_index: Option<usize>,
}

const SPAWNED_PRESENCE: std::ops::Range<u32> = 0x4000_0000..0x8000_0000;

#[derive(Clone, Copy, Debug)]
struct ScriptMoverCentitySample {
    quat: [f32; 4],
    skip: Option<&'static str>,
    hero_lighting: bool,
    less_frequent_lighting: bool,
}

impl ScriptMoverCentitySample {
    fn posed(quat: [f32; 4], hero_lighting: bool, less_frequent_lighting: bool) -> Self {
        Self {
            quat,
            skip: None,
            hero_lighting,
            less_frequent_lighting,
        }
    }

    fn skip(why: &'static str) -> Self {
        Self {
            quat: [0.0, 0.0, 0.0, 1.0],
            skip: Some(why),
            hero_lighting: false,
            less_frequent_lighting: false,
        }
    }
}

fn scene_quat_from_mover_sample(sample: Option<&ScriptMoverCentitySample>) -> Option<[f32; 4]> {
    let sample = sample?;
    if sample.skip.is_some() {
        return None;
    }
    Some(sample.quat)
}

#[derive(Default)]
pub(crate) struct ScriptModelPoseLocals {
    live_assets: Vec<usize>,
    live_ids: HashSet<u32>,
    keep: Vec<bool>,
    remap: Vec<Option<usize>>,
    last_assets_rev: Option<u64>,
}

#[derive(Default)]
pub(crate) struct ScriptModelTessLocals {
    last_assets_rev: Option<u64>,
    last_atlas: Option<render_scene::TextureHandle>,
    last_tess_rev: Option<u64>,
    last_material_generation: Option<render_material::MaterialGenerationId>,
    last_unbound_materials: usize,
    live_plan: Vec<usize>,
    product_to_plan: Vec<usize>,
    keep: Vec<bool>,
    remap: Vec<Option<usize>>,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<ScriptModelOwnerDraw>,
}

struct ScriptOwnerRow {
    entity: WorldScriptModelHandle,
    asset_index: usize,
    focused_owner_id: Option<u32>,
    model: asset_world::MapXModelAssetKey,
    world_from_local: Mat4,
    entnum: Option<u32>,
    camera_hidden: bool,
    lighting_origin: [f32; 3],
    lookup_fallback: u8,
    hero_lighting: bool,
    less_frequent_lighting: bool,
    caster_bound: render_scene::XModelCasterBound,
}

#[derive(Default)]
pub(crate) struct ScriptModelPoseProduct {
    assets: Vec<ScriptPosedAsset>,
    rows: Vec<ScriptOwnerRow>,
    producer_unavailable: bool,
    surface_material_unbound: usize,
    surface_material_first: Option<String>,
}

struct ScriptPosedAsset {
    key: asset_world::MapXModelAssetKey,
    dobj_state: xmodel_runtime::DObjSemanticState,
    camera_lods: Vec<Option<u8>>,
    skin_entries: Vec<dpvs_iw4::SceneEntSkinEntry>,
    gpu: gpu_skin::Pose,
}

impl ScriptModelPoseProduct {
    fn asset_index(
        &self,
        key: &asset_world::MapXModelAssetKey,
        dobj_state: &xmodel_runtime::DObjSemanticState,
        camera_lods: &[Option<u8>],
        gpu: Option<&gpu_skin::Pose>,
    ) -> Option<usize> {
        self.assets.iter().position(|asset| {
            gpu.map_or(asset.gpu.gaze_pose.is_none(), |gpu| {
                asset.gpu.geometry.id == gpu.geometry.id && asset.gpu.gaze_pose == gpu.gaze_pose
            }) && asset.camera_lods == camera_lods
                && &asset.key == key
                && &asset.dobj_state == dobj_state
        })
    }

    fn asset_matches_before_pose(
        &self,
        index: usize,
        key: &asset_world::MapXModelAssetKey,
        dobj_state: &xmodel_runtime::DObjSemanticState,
        camera_lods: &[Option<u8>],
        skin_entries: &[dpvs_iw4::SceneEntSkinEntry],
    ) -> bool {
        self.assets.get(index).is_some_and(|asset| {
            asset.gpu.gaze_pose.is_none()
                && asset.camera_lods == camera_lods
                && asset.skin_entries.as_slice() == skin_entries
                && &asset.key == key
                && &asset.dobj_state == dobj_state
        })
    }

    fn asset_index_before_pose(
        &self,
        key: &asset_world::MapXModelAssetKey,
        dobj_state: &xmodel_runtime::DObjSemanticState,
        camera_lods: &[Option<u8>],
        skin_entries: &[dpvs_iw4::SceneEntSkinEntry],
    ) -> Option<usize> {
        self.assets.iter().position(|asset| {
            asset.gpu.gaze_pose.is_none()
                && asset.camera_lods == camera_lods
                && asset.skin_entries.as_slice() == skin_entries
                && &asset.key == key
                && &asset.dobj_state == dobj_state
        })
    }

    fn clear_frame(&mut self) {
        self.rows.clear();
        self.producer_unavailable = false;
        self.surface_material_unbound = 0;
        self.surface_material_first = None;
    }

    fn refresh_material_gaps(&mut self) {
        self.surface_material_unbound = 0;
        self.surface_material_first = None;
        for asset in &self.assets {
            for (surface, authored) in asset
                .gpu
                .geometry
                .surfaces
                .iter()
                .zip(asset.gpu.geometry.authored.iter())
            {
                if authored.is_none() {
                    self.surface_material_unbound += 1;
                    if self.surface_material_first.is_none() {
                        self.surface_material_first =
                            Some(format!("{} surface={}", asset.key.0, surface.surface_index));
                    }
                }
            }
        }
    }
}

struct ScriptSceneSlot<'a> {
    skip: Option<&'static str>,
    skin_entries: &'a [dpvs_iw4::SceneEntSkinEntry],
}

fn script_scene_slot(scene: &render_scene::GfxScene, entnum: u32) -> ScriptSceneSlot<'_> {
    ScriptSceneSlot {
        skip: if scene.scene_ent_hidden(entnum) {
            Some("scene_ent_hidden")
        } else if scene.scene_ent_surface_count(entnum) == Some(0) {
            Some("scene_ent_empty")
        } else {
            None
        },
        skin_entries: scene
            .scene_ent_skinned_surfs(entnum)
            .map(|surfs| surfs.entries.as_slice())
            .unwrap_or(&[]),
    }
}

#[derive(Debug, Default)]
pub struct RenderFocus {
    pub frame: Option<RenderFocusFrame>,
}

impl RenderFocus {
    pub fn begin_frame(&mut self, owner_id: u32) {
        self.frame = Some(RenderFocusFrame::unresolved(owner_id, "owner_not_found"));
    }

    pub fn refuse(&mut self, owner_id: u32, model: &str, outcome: &'static str) {
        self.frame = Some(RenderFocusFrame {
            model: Some(model.to_owned()),
            ..RenderFocusFrame::unresolved(owner_id, outcome)
        });
    }
}

const PERF_FOCUS_ENV: &str = "IW4L_PERF_FOCUS";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RenderFocusSelector {
    ScriptModel(u32),
}

#[derive(Debug, Default)]
pub(crate) struct RenderFocusSelect {
    selector: Option<RenderFocusSelector>,
}

impl RenderFocusSelect {
    pub(crate) fn from_env() -> Result<Self, String> {
        let raw = match std::env::var(PERF_FOCUS_ENV) {
            Ok(raw) => raw,
            Err(std::env::VarError::NotPresent) => return Ok(Self::default()),
            Err(std::env::VarError::NotUnicode(_)) => {
                return Err(format!("{PERF_FOCUS_ENV} is not valid UTF-8"));
            }
        };
        if !perf::recording() {
            return Err(format!(
                "{PERF_FOCUS_ENV} requires IW4L_PERF=1; focused facts exist only in .pftrace"
            ));
        }
        let (kind, id) = raw.split_once(':').ok_or_else(|| {
            format!("invalid {PERF_FOCUS_ENV}={raw:?}; expected script_model:<u32>")
        })?;
        let id = id
            .parse::<u32>()
            .map_err(|_| format!("invalid {PERF_FOCUS_ENV}={raw:?}; owner id must be u32"))?;
        let selector = match kind {
            "script_model" => RenderFocusSelector::ScriptModel(id),
            _ => {
                return Err(format!(
                    "unsupported {PERF_FOCUS_ENV} kind {kind:?}; supported: script_model"
                ));
            }
        };
        Ok(Self {
            selector: Some(selector),
        })
    }

    fn script_model_id(&self) -> Option<u32> {
        self.selector.map(|RenderFocusSelector::ScriptModel(id)| id)
    }
}

pub(crate) fn run_script_model_occupy(
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    sync_spawned_scene_models(scene, net);
    apply_presented_script_model_dobjs(scene, net);
    apply_script_mover_centity_pose(scene, net, anim);
    occupy_script_model_scene_ents(scene, net, anim, assets);
}

pub(crate) fn run_script_model_pose_and_commit(
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    publish_script_model_dobjs(scene, anim, assets);
    gaze::update(scene, net, anim, assets);
    publish_script_model_bolt_poses(scene, anim, assets);
    pose_script_models(scene, net, anim, assets);
    commit_script_model_draw_plan(scene, anim, assets);
}

fn sync_spawned_scene_models(
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
) {
    let _perf_scope = perf::span!("present_script_model_spawn", "iw4l.render");
    let level = Some(&net.client_level);
    let presented = Some(&net.presented);
    let store = &mut scene.script_models;
    let Some(snapshot) = presented.and_then(|p| p.snapshot()) else {
        store.retain(|entry| entry.spawned_source.is_none());
        return;
    };
    let movers: std::collections::HashMap<u32, &sim::ScriptMoverGentity> = snapshot
        .meta
        .script_movers
        .iter()
        .filter(|m| SPAWNED_PRESENCE.contains(&m.id.to_wire()))
        .map(|m| (m.id.to_wire(), m))
        .collect();
    store.retain(|entry| {
        let Some(source) = entry.spawned_source else {
            return true;
        };
        match movers.get(&source) {
            Some(mover) => {
                entry.instance.gentity_number = u16::try_from(mover.state.number).ok();
                true
            }
            None => false,
        }
    });
    let known: std::collections::HashSet<u32> = store
        .iter()
        .filter_map(|entry| entry.spawned_source)
        .collect();
    for (owner, state) in &snapshot.meta.entity_dobjs {
        let Some(id) = owner.script_model() else {
            continue;
        };
        let source = id.to_wire();
        if known.contains(&source) {
            continue;
        }
        let Some(mover) = movers.get(&source) else {
            continue;
        };
        let Some(base) = state.composition.models.first() else {
            continue;
        };
        let origin = mover.state.tr_base;
        let Some(matrix) = level.and_then(|level| {
            level
                .content
                .simulation_model_transform(origin, mover.state.apos_tr_base)
        }) else {
            continue;
        };
        let transform = LocalPose::from_matrix(matrix);
        store.push(
            WorldScriptModelInstance {
                world: if level.is_some_and(|level| level.content.atlas().is_some()) {
                    asset_core::world_frame::SimPoint::from_slab(origin).world()
                } else {
                    asset_core::atlas::WorldId(0)
                },
                id: asset_world::ScriptModelId::from_source_ordinal(source),
                authority_owner: Some(*owner),
                current_model: asset_world::MapXModelAssetKey(base.model.clone()),
                transform,
                lighting_origin: transform.translation.to_array(),
                dobj_state: state.clone(),
                metadata: asset_world::ScriptModelMetadata::default(),
                gentity_number: u16::try_from(mover.state.number).ok(),
            },
            transform,
            SceneVisibility::Hidden,
            Some(source),
        );
    }
}

fn apply_presented_script_model_dobjs(
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
) {
    let _perf_scope = perf::span!("present_script_model_state", "iw4l.render");
    let presented = Some(&net.presented);
    let owners = &mut scene.script_models;
    let Some(snapshot) = presented.and_then(|value| value.snapshot()) else {
        return;
    };
    let mut by_owner: std::collections::BTreeMap<
        sim::AuthorityModelOwner,
        &xmodel_runtime::DObjSemanticState,
    > = std::collections::BTreeMap::new();
    for (owner, state) in &snapshot.meta.entity_dobjs {
        by_owner.entry(*owner).or_insert(state);
    }
    let hidden: std::collections::BTreeSet<_> = snapshot
        .meta
        .script_movers
        .iter()
        .filter(|mover| mover.state.e_flags & entity_iw4::CG_SCRIPT_MOVER_NODRAW != 0)
        .map(|mover| mover.id)
        .collect();
    for entry in owners.iter_mut() {
        let owner = &mut entry.instance;
        let visibility = &mut entry.visibility;
        if owner
            .authority_owner
            .and_then(|owner| owner.script_model())
            .is_some_and(|id| hidden.contains(&id))
        {
            *visibility = SceneVisibility::Hidden;
            continue;
        }
        let Some(authority_owner) = owner.authority_owner else {
            *visibility = SceneVisibility::Hidden;
            continue;
        };
        let Some(state) = by_owner.get(&authority_owner).copied() else {
            *visibility = SceneVisibility::Hidden;
            continue;
        };
        let Some(base) = state.composition.models.first() else {
            *visibility = SceneVisibility::Hidden;
            continue;
        };
        if owner.current_model.0 != base.model {
            owner.current_model = asset_world::MapXModelAssetKey(base.model.clone());
        }
        if owner.dobj_state != *state {
            owner.dobj_state = state.clone();
        }

        *visibility = SceneVisibility::Visible;
    }
}

fn sample_script_mover_pose(
    runtime: &net::CEntityRuntime,
    at_time_ms: i32,
) -> ([f32; 3], [f32; 3]) {
    runtime.pose_at(at_time_ms)
}

fn apply_script_mover_centity_pose(
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::RenderAnimState,
) {
    let slots = &net.centity_slots;
    let presented = &net.presented;
    let owners = &mut scene.script_models;
    let persist = &mut anim.script_model_dobjs;
    let cg_clock = Some(&net.frame_clock);
    let level = Some(&net.client_level);
    persist.mover_pose.clear();
    let Some(snapshot) = presented.snapshot() else {
        return;
    };
    let at_time = cg_clock
        .filter(|clock| clock.started())
        .map(|clock| clock.time())
        .unwrap_or_else(|| sim::level_time_ms(snapshot.tick));
    let at_time = presented.entity_pose_time_ms(at_time);
    for entry in owners.iter_mut() {
        let owner = &mut entry.instance;
        let transform = &mut entry.pose;
        let visibility = &mut entry.visibility;
        let mapent = owner.id.source_ordinal();
        let Some(number) = owner.gentity_number else {
            continue;
        };
        let Some(slot) = slots.get_number(number) else {
            persist
                .mover_pose
                .insert(mapent, ScriptMoverCentitySample::skip("no_slot"));
            continue;
        };
        let runtime = &slot.runtime;
        let (origin, angles) = sample_script_mover_pose(runtime, at_time);

        let Some(pose) = level.and_then(|level| {
            owner.apply_simulation_pose(&level.content, origin, angles, transform.scale)
        }) else {
            persist
                .mover_pose
                .insert(mapent, ScriptMoverCentitySample::skip("world_unavailable"));
            *visibility = SceneVisibility::Hidden;
            continue;
        };
        *transform = pose;
        persist.mover_pose.insert(
            mapent,
            ScriptMoverCentitySample::posed(
                pose.rotation.to_array(),
                runtime.current.e_flags & entity_iw4::SP_HERO_ONLY_LIGHTING != 0,
                runtime.current.e_flags & entity_iw4::SP_LESS_FREQUENT_LIGHTING != 0,
            ),
        );
    }
}

fn is_weapon_camera_vehicle(
    owner: &WorldScriptModelInstance,
    presented: &net::PresentedSnapshot,
    local: sim::ClientId,
) -> bool {
    presented
        .snapshot()
        .and_then(|snapshot| snapshot.meta.for_client(local))
        .and_then(|meta| meta.linked_weapon_view)
        .is_some_and(|view| {
            owner
                .gentity_number
                .is_some_and(|number| i32::from(number) == view.entity_num)
        })
}

fn occupy_script_model_scene_ents(
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    let _perf_scope = perf::span!("present_script_scene_ents", "iw4l.render");
    let Some(scene_models) = assets.scene_models else {
        return;
    };
    let persist = &anim.script_model_dobjs;
    let cameras = &scene.active_camera;
    let owners = &scene.script_models;
    let scene_submissions = &mut anim.scene_submissions;
    let lod_skinned = &scene.lod_ramp_skinned_dvar;
    let presentation = net.local_presentation();
    let undrawable = &mut anim.script_model_undrawable;
    let eye = cameras
        .fpv_view()
        .map(|(xf, _, _)| xf.translation().to_array());
    let skinned_ramp = lod_skinned.args();
    for entry in owners.iter() {
        let owner = &entry.instance;
        let transform = &entry.pose;
        let visibility = &entry.visibility;
        if is_weapon_camera_vehicle(owner, presentation.presented, presentation.local.0) {
            continue;
        }
        if *visibility == SceneVisibility::Hidden {
            continue;
        }
        let Some(skels) = presented_skel_arcs(&scene_models.0, &owner.dobj_state) else {
            for descriptor in &owner.dobj_state.composition.models {
                let why = match scene_models.0.get_name(&descriptor.model) {
                    None => "not in the scene catalog",
                    Some(asset_world::MapXModelSceneAsset::Unavailable { reason }) => reason,
                    Some(asset_world::MapXModelSceneAsset::Captured { skel, .. })
                        if skel.pose.is_none() =>
                    {
                        "no pose source"
                    }
                    Some(_) => continue,
                };
                if undrawable.insert(descriptor.model.to_string()) {
                    diag::warn!(World, "script model {} not drawn: {why}", descriptor.model);
                }
            }
            continue;
        };
        let skel_refs: Vec<&asset_model::ModelSkel> =
            skels.iter().map(|skel| skel.as_ref()).collect();
        if lod_culled(
            &skel_refs,
            transform.translation.to_array(),
            eye,
            &skinned_ramp,
        ) {
            continue;
        }
        let origin = transform.translation.to_array();
        let quat = scene_quat_from_mover_sample(persist.mover_pose.get(&owner.id.source_ordinal()));
        let Some(entnum) = owner.gentity_number.map(u32::from) else {
            continue;
        };
        let lod_view = Some(DObjLodView {
            origin,
            eye: eye.map(Vec3::from_array),
            ramp: &skinned_ramp,
        });
        let camera_lods: Vec<Option<u8>> = skels
            .iter()
            .map(|skel| submodel_camera_lod(skel, lod_view))
            .collect();
        let hide = *owner.dobj_state.hide_part_bits.words();
        let models: Vec<AnimDObjSceneModel> = skels
            .iter()
            .zip(camera_lods.iter())
            .map(|(skel, lod)| AnimDObjSceneModel {
                lod: lod.map(|lod| i8::try_from(lod).unwrap_or(-1)).unwrap_or(-1),
                bone_count: u8::try_from(skel.bones.len()).unwrap_or(u8::MAX),
                skel: std::sync::Arc::clone(skel),
            })
            .collect();
        scene_submissions.write(AnimDObjSceneSubmission {
            render_fx_flags: if persist
                .mover_pose
                .get(&owner.id.source_ordinal())
                .is_some_and(|sample| sample.hero_lighting)
            {
                0x100
            } else {
                0
            },
            has_tree: owner.dobj_state.tree.is_some(),
            origin,
            lighting_origin: owner.lighting_origin_at(transform),
            radius: skels.iter().find_map(|skel| skel.radius),
            entnum,
            quat,
            occupy_model_n: u8::try_from(models.len()).unwrap_or(u8::MAX),
            models,
            hide_part_bits: hide,
            store_skin: true,
        });
    }
}

fn pose_script_models(
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    let _perf_scope = perf::span!("present_script_model_pose", "iw4l.render");
    let atlas = scene.model_lighting_atlas.as_ref();
    let atpoint = &scene.dyn_atpoint_lookup;
    let facts = &scene.world_present_facts;
    let xanims = assets.models.map(|t| &**t);
    let cameras = &scene.active_camera;
    let owners = &scene.script_models;
    let persist = &mut anim.script_model_dobjs;
    let prepared = &anim.prepared_model_materials;
    let product = &mut anim.script_model_pose_product;
    let select = &anim.render_focus_select;
    let focus = &mut anim.render_focus;
    let locals = &mut anim.script_model_pose_locals;
    let gpu_cache = &mut anim.script_model_gpu_skin_cache;
    let lod_skinned = &scene.lod_ramp_skinned_dvar;
    let gfx_scene = &scene.host_gfx_scene;
    let sun_casters = &scene.prepared_sun_shadow_frame;
    let cell_vis = &scene.published_cell_vis;
    let native_cells = &scene.world_dpvs_cells;
    let presented = &net.presented;
    let local = &net.local_present_client;
    let focus_id = select.script_model_id();
    if let Some(id) = focus_id {
        focus.begin_frame(id);
    }
    product.clear_frame();
    let live_assets = &mut locals.live_assets;
    let live_ids = &mut locals.live_ids;
    let keep = &mut locals.keep;
    let remap = &mut locals.remap;
    live_assets.clear();
    live_ids.clear();
    let producer_ready = assets.scene_models.is_some() && atlas.is_some() && facts.spawned;
    if !producer_ready {
        if let Some(id) = focus_id {
            focus.frame = Some(RenderFocusFrame::unresolved(id, "producer_unavailable"));
        }
        product.producer_unavailable = true;
        product.assets.clear();
        persist.by_id.clear();
        return;
    }
    let Some(scene_models) = assets.scene_models else {
        return;
    };
    let assets_rev = Some(scene_models.rev());
    if locals.last_assets_rev != assets_rev {
        locals.last_assets_rev = assets_rev;
        product.assets.clear();
        gpu_cache.clear();
    }
    let planes = fpv_frustum_planes(cameras);
    let eye = cameras
        .fpv_view()
        .map(|(xf, _, _)| xf.translation().to_array());
    let skinned_ramp = lod_skinned.args();
    for entry in owners.iter() {
        let entity = entry.id;
        let owner = &entry.instance;
        let transform = &entry.pose;
        let visibility = &entry.visibility;
        if is_weapon_camera_vehicle(owner, presented, local.0) {
            continue;
        }
        let owner_id = owner
            .authority_owner
            .and_then(|owner| owner.script_model())
            .map(|id| id.to_wire());
        let focused_owner_id = focus_id.filter(|wanted| owner_id == Some(*wanted));
        if let Some(id) = focused_owner_id {
            focus.refuse(id, &owner.current_model.0, "unclassified_branch");
        }
        if *visibility == SceneVisibility::Hidden {
            if let Some(id) = focused_owner_id {
                focus.refuse(id, &owner.current_model.0, "hidden");
            }
            continue;
        }
        let entnum = owner.gentity_number.map(u32::from);

        let slot = entnum.map(|entnum| script_scene_slot(&gfx_scene.scene, entnum));
        let portal_views = !cell_vis.views.is_empty();
        let mut walk_hidden = entnum.is_some_and(|entnum| gfx_scene.scene.scene_ent_hidden(entnum));
        if let Some(why) = slot.as_ref().and_then(|slot| slot.skip)
            && !walk_hidden
            && !portal_views
        {
            if let Some(id) = focused_owner_id {
                focus.refuse(id, &owner.current_model.0, why);
            }
            continue;
        }
        let Some(skels) = presented_skels(&scene_models.0, &owner.dobj_state) else {
            if let Some(id) = focused_owner_id {
                focus.refuse(id, &owner.current_model.0, "skeleton_unavailable");
            }
            continue;
        };
        let (world, placed) = (owner.world.index(), *transform);
        let origin = placed.translation.to_array();
        let radius = skels
            .first()
            .and_then(|skel| skel.radius)
            .unwrap_or(1.0)
            .max(1.0);
        let caster_bound = render_scene::XModelCasterBound { origin, radius };
        let visible_in_view = portal_views.then(|| {
            native_cells.for_world(world).is_some_and(|cells| {
                cell_vis.views.iter().any(|view| {
                    (view.shared || view.world == world)
                        && view.admits_bounds(
                            cells,
                            dpvs_iw4::Bounds::from_mid_half(origin, [radius; 3]),
                        )
                })
            })
        });
        if let Some(visible) = visible_in_view {
            walk_hidden = !visible;
        }
        if walk_hidden
            && ((portal_views && world != cell_vis.world) || !sun_casters.admits(caster_bound))
        {
            if let Some(id) = focused_owner_id {
                focus.refuse(id, &owner.current_model.0, "scene_ent_hidden");
            }
            continue;
        }

        let eye = crate::occupancy::dyn_ent::portal_lod_eye(cell_vis, world, origin, eye);
        if lod_culled(&skels, origin, eye, &skinned_ramp) {
            if let Some(id) = focused_owner_id {
                focus.refuse(id, &owner.current_model.0, "lod_culled");
            }
            continue;
        }
        let lod_view = Some(DObjLodView {
            origin,
            eye: eye.map(Vec3::from_array),
            ramp: &skinned_ramp,
        });
        let camera_lods: Vec<Option<u8>> = skels
            .iter()
            .map(|skel| submodel_camera_lod(skel, lod_view))
            .collect();

        let asset_index = if let Some(id) = owner_id {
            if compose_or_reuse_script_dobj(
                persist,
                id,
                &scene_models.0,
                &owner.dobj_state,
                prepared,
            )
            .is_none()
            {
                persist.by_id.remove(&id);
                continue;
            }
            live_ids.insert(id);
            let Some(slot_dobj) = persist.by_id.get(&id) else {
                continue;
            };
            let skin_entries = if portal_views {
                &[][..]
            } else {
                slot.as_ref().map(|slot| slot.skin_entries).unwrap_or(&[])
            };
            let gaze = slot_dobj
                .gaze
                .as_ref()
                .and_then(|gaze| gaze.pose.as_ref().zip(gaze.bones.as_deref()));
            let hint = slot_dobj.last_asset_index;
            let index = if gaze.is_none()
                && let Some(idx) = hint.filter(|&idx| {
                    product.asset_matches_before_pose(
                        idx,
                        &owner.current_model,
                        &owner.dobj_state,
                        &camera_lods,
                        skin_entries,
                    )
                })
            {
                idx
            } else if gaze.is_none()
                && let Some(index) = product.asset_index_before_pose(
                    &owner.current_model,
                    &owner.dobj_state,
                    &camera_lods,
                    skin_entries,
                )
            {
                index
            } else {
                let Ok(request) = owner.dobj_state.resolve_request(|name| {
                    xanims
                        .map(|state| &state.animations)?
                        .0
                        .clip(asset_core::FamilyId::IW4, name)
                }) else {
                    continue;
                };
                let keys: Vec<_> = owner
                    .dobj_state
                    .composition
                    .models
                    .iter()
                    .map(|model| model.model.as_str())
                    .collect();
                let Some(pre) = gpu_skin::precompute_pose(
                    &skels,
                    &keys,
                    &slot_dobj.dobj,
                    &request,
                    gaze,
                    &camera_lods,
                    skin_entries,
                ) else {
                    continue;
                };
                let Some(gpu) = gpu_skin::finish_pose(
                    gpu_cache,
                    &scene_models.0,
                    &skels,
                    &slot_dobj.dobj,
                    pre,
                ) else {
                    continue;
                };
                if let Some(index) = product.asset_index(
                    &owner.current_model,
                    &owner.dobj_state,
                    &camera_lods,
                    Some(&gpu),
                ) {
                    index
                } else {
                    append_or_overwrite_script_pose(
                        product,
                        live_assets,
                        owner.current_model.clone(),
                        owner.dobj_state.clone(),
                        camera_lods,
                        skin_entries.to_vec(),
                        gpu,
                    )
                }
            };
            if let Some(slot_mut) = persist.by_id.get_mut(&id) {
                slot_mut.last_asset_index = Some(index);
            }
            live_assets.push(index);
            let clip = owner.dobj_state.tree.as_ref().and_then(|tree| {
                tree.nodes
                    .iter()
                    .filter(|node| node.state.weight > 0.0)
                    .find_map(|node| node.clip.as_deref())
            });
            perf::instant!("truck", "iw4l.sim", |ctx| {
                let (script_model_id, death_clip, present_gap): (u32, Option<&str>, Option<&str>) =
                    (id, clip, Some("posed"));
                ctx.arg("script_model_id", i64::from(script_model_id));

                ctx.arg("death_clip", death_clip);
                ctx.arg("present_gap", present_gap);
            });
            index
        } else {
            let Some(index) =
                product.asset_index(&owner.current_model, &owner.dobj_state, &camera_lods, None)
            else {
                if let Some(id) = focused_owner_id {
                    focus.refuse(id, &owner.current_model.0, "posed_asset_unavailable");
                }
                continue;
            };
            index
        };
        let box_half = crate::script_model_lighting_box_half(
            &scene_models.0,
            &owner.dobj_state.composition.models,
        );
        product.rows.push(ScriptOwnerRow {
            entity,
            asset_index,
            focused_owner_id,
            model: owner.current_model.clone(),
            world_from_local: placed.to_matrix(),
            entnum,
            camera_hidden: visible_in_view.map_or_else(
                || walk_hidden || sphere_behind_frustum(origin, radius, &planes),
                |visible| !visible,
            ),
            lighting_origin: owner.lighting_origin_at(transform),
            lookup_fallback: atpoint.fallback(owner.lighting_origin_at(transform), box_half),
            hero_lighting: persist
                .mover_pose
                .get(&owner.id.source_ordinal())
                .is_some_and(|sample| sample.hero_lighting),
            less_frequent_lighting: persist
                .mover_pose
                .get(&owner.id.source_ordinal())
                .is_some_and(|sample| sample.less_frequent_lighting),
            caster_bound,
        });
    }
    persist
        .by_id
        .retain(|id, slot| live_ids.contains(id) || slot.gaze.is_some());
    keep.clear();
    keep.resize(product.assets.len(), false);
    for &index in live_assets.iter() {
        if let Some(slot) = keep.get_mut(index) {
            *slot = true;
        }
    }
    remap.clear();
    remap.resize(keep.len(), None);
    let mut next_index = 0usize;
    for (old_index, &is_live) in keep.iter().enumerate() {
        if is_live {
            remap[old_index] = Some(next_index);
            next_index += 1;
        }
    }
    let old = std::mem::take(&mut product.assets);
    let mut next = Vec::with_capacity(next_index);
    for (old_index, asset) in old.into_iter().enumerate() {
        if keep.get(old_index).copied().unwrap_or(false) {
            next.push(asset);
        }
    }
    product.assets = next;
    gpu_cache.prune();
    product.refresh_material_gaps();
    for row in &mut product.rows {
        if let Some(index) = remap.get(row.asset_index).copied().flatten() {
            row.asset_index = index;
        }
    }
    for slot in persist.by_id.values_mut() {
        slot.last_asset_index = slot
            .last_asset_index
            .and_then(|idx| remap.get(idx).copied().flatten());
    }
}

fn commit_script_model_draw_plan(
    scene: &mut render_scene::RenderSceneState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    let _perf_scope = perf::span!("present_script_model_commit", "iw4l.render");
    let atlas = scene.model_lighting_atlas.as_ref();
    let facts = &scene.world_present_facts;
    let plan = &mut anim.script_model_draw_plan;
    let product = &anim.script_model_pose_product;
    let focus = &mut anim.render_focus;
    let model_materials = &anim.prepared_model_materials;
    let locals = &mut anim.script_model_tess_locals;
    let last_material_generation = &mut locals.last_material_generation;
    let last_unbound_materials = &mut locals.last_unbound_materials;
    let live_plan = &mut locals.live_plan;
    let product_to_plan = &mut locals.product_to_plan;
    let keep = &mut locals.keep;
    let remap = &mut locals.remap;
    let draws = &mut locals.draws;
    let owners = &mut locals.owners;
    plan.skin_jobs.clear();
    if product.producer_unavailable {
        plan.publish_no_rows();
        return;
    }
    if !facts.spawned {
        plan.publish_no_rows();
        return;
    }
    let (Some(scene_models), Some(atlas)) = (assets.scene_models, atlas) else {
        plan.publish_no_rows();
        return;
    };
    let assets_rev = Some(scene_models.rev());
    let atlas_id = Some(atlas.image.clone());
    let tess_rev = Some(scene.tess_materials.rev());
    let assets_changed = locals.last_assets_rev != assets_rev;
    let atlas_changed = locals.last_atlas != atlas_id;
    let tess_changed = locals.last_tess_rev != tess_rev;
    locals.last_assets_rev = assets_rev;
    locals.last_atlas = atlas_id;
    locals.last_tess_rev = tess_rev;
    let tess = &*scene.tess_materials;

    let material_generation = tess.catalog().generation_id();

    let catalog_reset = assets_changed
        || atlas_changed
        || tess_changed
        || *last_material_generation != Some(material_generation);
    if catalog_reset {
        plan.reset_geometry();
        *last_material_generation = Some(material_generation);
    }
    draws.clear();
    owners.clear();
    live_plan.clear();
    product_to_plan.clear();
    product_to_plan.resize(product.assets.len(), 0);
    for (product_index, posed) in product.assets.iter().enumerate() {
        let geometry = &posed.gpu.geometry;
        let exact = plan.assets.iter().position(|asset| {
            asset.gpu_geometry_id == geometry.id
                && asset.key == posed.key
                && asset.dobj_state == posed.dobj_state
                && asset.camera_lods == posed.camera_lods
        });
        let reusable = plan.assets.iter().enumerate().find_map(|(index, asset)| {
            (asset.gpu_geometry_id == geometry.id && !live_plan.contains(&index)).then_some(index)
        });
        let plan_index = if let Some(index) = exact.or(reusable) {
            plan.assets[index].dobj_state = posed.dobj_state.clone();
            plan.assets[index].key = posed.key.clone();
            plan.assets[index].camera_lods = posed.camera_lods.clone();
            index
        } else {
            let materials = geometry
                .authored
                .iter()
                .map(|authored| {
                    model_materials
                        .authored(tess.catalog(), (*authored)?)
                        .cloned()
                })
                .collect::<Vec<_>>();
            let index = append_script_model_asset(
                plan,
                posed.key.clone(),
                posed.dobj_state.clone(),
                posed.camera_lods.clone(),
                &geometry.surfaces,
                &materials,
            );
            plan.assets[index].gpu_geometry_id = geometry.id;
            index
        };
        product_to_plan[product_index] = plan_index;
        live_plan.push(plan_index);
    }
    if product.surface_material_unbound != *last_unbound_materials {
        *last_unbound_materials = product.surface_material_unbound;
        if product.surface_material_unbound == 0 {
            diag::info!(World, "script model surface materials: READY");
        } else {
            diag::warn!(
                World,
                "script model surfaces without a bound material: {} (first {});              MapXModelSceneCatalog resolved={}",
                product.surface_material_unbound,
                product.surface_material_first.as_deref().unwrap_or("-"),
                u8::from(scene_models.0.materials_resolved()),
            );
        }
    }
    keep.clear();
    keep.resize(plan.assets.len(), false);
    for &index in live_plan.iter() {
        if let Some(slot) = keep.get_mut(index) {
            *slot = true;
        }
    }
    remap.clear();
    remap.resize(keep.len(), None);
    let mut next_index = 0usize;
    for (old_index, &is_live) in keep.iter().enumerate() {
        if is_live {
            remap[old_index] = Some(next_index);
            next_index += 1;
        }
    }
    retain_script_model_assets(plan, keep);
    finish_script_model_draw_plan(plan);
    let mut published_skin = vec![false; plan.assets.len()];
    for (product_index, posed) in product.assets.iter().enumerate() {
        let Some(index) = remap.get(product_to_plan[product_index]).copied().flatten() else {
            continue;
        };
        if std::mem::replace(&mut published_skin[index], true) {
            continue;
        }
        let placements = plan.assets[index].gpu_surfaces.clone();
        for placement in placements {
            let part = &posed.gpu.geometry.parts[placement.source_surface];
            assert_eq!(
                part.shape.vertices().len(),
                placement.vertex_count as usize,
                "script skin placement count"
            );
            plan.skin_jobs.push(render_frame::skinning::PackedSkinJob {
                shape: std::sync::Arc::clone(&part.shape),
                bones: std::sync::Arc::clone(&posed.gpu.palettes[part.model]),
                ranges: std::sync::Arc::clone(&part.ranges),
                destination: placement.first_vertex,
                offset: [0.0; 3],
            });
        }
    }

    let lighting_requests = &mut scene.model_lighting_requests;
    for row in &product.rows {
        let Some(&plan_index) = product_to_plan.get(row.asset_index) else {
            if let Some(id) = row.focused_owner_id {
                focus.refuse(id, &row.model.0, "posed_asset_unavailable");
            }
            continue;
        };
        let Some(asset_index) = remap.get(plan_index).copied().flatten() else {
            if let Some(id) = row.focused_owner_id {
                focus.refuse(id, &row.model.0, "posed_asset_unavailable");
            }
            continue;
        };
        let surface_count = plan.assets[asset_index].surfaces.len();
        let pending_lighting = (!row.camera_hidden).then(|| {
            lighting_requests.request(ModelLightingRequest {
                owner: ModelLightingOwner::ScriptModel(row.entity),
                origin: row.lighting_origin,
                lookup_fallback: row.lookup_fallback,
                hero_lighting: row.hero_lighting,
                less_frequent_lighting: row.less_frequent_lighting,
            })
        });
        let object_id = (owners.len() as u16).saturating_add(0x200);
        if let Some(id) = row.focused_owner_id {
            focus.frame = Some(RenderFocusFrame {
                owner_id: id,
                model: Some(row.model.0.clone()),
                outcome: if surface_count == 0 {
                    "planned_empty"
                } else {
                    "planned"
                },
                object_id: Some(object_id),
                camera_hidden: Some(row.camera_hidden),
                lighting_handle: None,
                planned_surfaces: u32::try_from(surface_count).unwrap_or(u32::MAX),
            });
        }
        owners.push(ScriptModelOwnerDraw {
            entity: row.entity,
            current_model: row.model.clone(),
            object_id,
        });
        for &(surface, material) in &plan.assets[asset_index].surfaces {
            draws.push(XModelSurfaceDraw {
                surface,
                material,
                world_from_local: row.world_from_local,
                lighting_handle: 0,
                pending_lighting,
                colour_refusal: row
                    .camera_hidden
                    .then_some(XModelColourRefusal::CameraFrustum),
                object_id,
                scene_light_index: 0,
                reflection_probe_index: 0,
                packed_lighting: None,
                is_scope: false,
                scene_entnum: row.entnum,
                body_client: None,
                caster_bound: Some(row.caster_bound),
            });
        }
    }
    plan.publish_frame_rows(draws, owners);
}

fn append_or_overwrite_script_pose(
    product: &mut ScriptModelPoseProduct,
    live_assets: &[usize],
    key: asset_world::MapXModelAssetKey,
    dobj_state: xmodel_runtime::DObjSemanticState,
    camera_lods: Vec<Option<u8>>,
    skin_entries: Vec<dpvs_iw4::SceneEntSkinEntry>,
    gpu: gpu_skin::Pose,
) -> usize {
    if let Some(index) = product
        .assets
        .iter()
        .enumerate()
        .find_map(|(index, asset)| {
            let matches = asset.key == key
                && asset.camera_lods == camera_lods
                && script_model_pose_topology_matches(&asset.dobj_state, &dobj_state)
                && !live_assets.contains(&index);
            matches.then_some(index)
        })
    {
        product.assets[index] = ScriptPosedAsset {
            key,
            dobj_state,
            camera_lods,
            skin_entries,
            gpu,
        };
        return index;
    }
    let index = product.assets.len();
    product.assets.push(ScriptPosedAsset {
        key,
        dobj_state,
        camera_lods,
        skin_entries,
        gpu,
    });
    index
}

fn script_dobj_reuse_key(
    state: &xmodel_runtime::DObjSemanticState,
) -> xmodel_runtime::DObjReuseKey {
    let mut parts = Vec::with_capacity(state.composition.models.len() * 2);
    for model in &state.composition.models {
        parts.push(model.model.as_str());
        parts.push(model.attach_tag.as_deref().unwrap_or(""));
    }
    xmodel_runtime::DObjReuseKey {
        e_type: entity_iw4::ET_SCRIPTMOVER,
        model: xmodel_runtime::model_token(&parts),
    }
}

fn script_model_pose_topology_matches(
    retained: &xmodel_runtime::DObjSemanticState,
    incoming: &xmodel_runtime::DObjSemanticState,
) -> bool {
    retained.composition == incoming.composition
        && retained.requested_parts == incoming.requested_parts
        && retained.hide_part_bits == incoming.hide_part_bits
        && match (&retained.tree, &incoming.tree) {
            (None, None) => true,
            (Some(retained), Some(incoming)) => {
                retained.definition_revision == incoming.definition_revision
                    && retained.nodes.len() == incoming.nodes.len()
                    && retained.nodes.iter().zip(&incoming.nodes).all(|(a, b)| {
                        a.parent == b.parent
                            && a.kind == b.kind
                            && a.clip == b.clip
                            && a.parts == b.parts
                    })
            }
            _ => false,
        }
}

pub(crate) fn presented_skel_arcs(
    catalog: &asset_world::MapXModelSceneCatalog,
    state: &xmodel_runtime::DObjSemanticState,
) -> Option<Vec<std::sync::Arc<asset_model::ModelSkel>>> {
    let mut skels = Vec::with_capacity(state.composition.models.len());
    for descriptor in &state.composition.models {
        let skel = match catalog.get_name(&descriptor.model)? {
            asset_world::MapXModelSceneAsset::Captured { skel, .. } => std::sync::Arc::clone(skel),
            asset_world::MapXModelSceneAsset::Unavailable { .. } => return None,
        };
        skel.pose.as_ref()?;
        skels.push(skel);
    }
    Some(skels)
}

pub(crate) fn presented_skels<'a>(
    catalog: &'a asset_world::MapXModelSceneCatalog,
    state: &xmodel_runtime::DObjSemanticState,
) -> Option<Vec<&'a asset_model::ModelSkel>> {
    let mut skels = Vec::with_capacity(state.composition.models.len());
    for descriptor in &state.composition.models {
        let skel = match catalog.get_name(&descriptor.model)? {
            asset_world::MapXModelSceneAsset::Captured { skel, .. } => skel.as_ref(),
            asset_world::MapXModelSceneAsset::Unavailable { .. } => return None,
        };
        skel.pose.as_ref()?;
        skels.push(skel);
    }
    Some(skels)
}

pub fn collect_presented_models<'a>(
    catalog: &'a asset_world::MapXModelSceneCatalog,
    state: &xmodel_runtime::DObjSemanticState,
) -> CollectPresentedModelsOutput<'a> {
    let mut skels = Vec::with_capacity(state.composition.models.len());
    let mut attaches = Vec::with_capacity(state.composition.models.len());
    for (index, descriptor) in state.composition.models.iter().enumerate() {
        let skel = match catalog.get_name(&descriptor.model)? {
            asset_world::MapXModelSceneAsset::Captured { skel, .. } => skel,
            asset_world::MapXModelSceneAsset::Unavailable { .. } => return None,
        };
        let attach = match (descriptor.parent_model, descriptor.attach_tag.as_ref()) {
            (None, None) if index == 0 => None,
            (Some(parent), Some(tag)) if usize::from(parent) < index => {
                Some(xmodel_runtime::Attach {
                    parent_model: usize::from(parent),
                    tag: tag.clone(),
                })
            }
            _ => return None,
        };
        skels.push(skel.as_ref());
        attaches.push(attach);
    }
    let models = skels
        .iter()
        .zip(&attaches)
        .map(|(skel, attach)| Some((skel.pose.as_ref()?, attach.clone())))
        .collect::<Option<Vec<_>>>()?;
    Some((models, skels))
}

fn compose_or_reuse_script_dobj(
    persist: &mut ScriptModelDobjs,
    id: u32,
    catalog: &asset_world::MapXModelSceneCatalog,
    state: &xmodel_runtime::DObjSemanticState,
    prepared: &crate::anim::model_materials::PreparedModelMaterials,
) -> Option<()> {
    let key = script_dobj_reuse_key(state);
    let reuse = persist
        .by_id
        .get(&id)
        .is_some_and(|slot| xmodel_runtime::reuse_matches(slot.reuse_key, key));
    if reuse {
        return Some(());
    }
    let (specs, _) = collect_presented_models(catalog, state)?;
    let single = match state.composition.models.as_slice() {
        [only] => prepared.scene_dobj(&only.model).cloned(),
        _ => None,
    };
    let dobj = match single {
        Some(dobj) => dobj,
        None => std::sync::Arc::new(xmodel_runtime::DObj::build(&specs).ok()?),
    };
    persist.by_id.insert(
        id,
        PersistentScriptDobj {
            dobj,
            reuse_key: key,
            gaze: None,
            last_asset_index: None,
        },
    );
    Some(())
}

/// Material keys follow DObj model order and retain each map's capture domain;
/// the skeleton itself keeps its native model name.
fn script_skin_matrices(
    dobj: &xmodel_runtime::DObj,
    request: &xmodel_runtime::DObjPoseRequest,
    material_keys: &[&str],
) -> Option<Vec<Mat4>> {
    let world = {
        let _scope = perf::span!("present_pose_xanim", "iw4l.render");
        match xmodel_runtime::pose_dobj(dobj, request, Mat4::IDENTITY) {
            Ok(world) => world,
            Err(error) => {
                let reason = format!("{error:?}");
                perf::instant!("script_model_pose_refused", "iw4l.render",
                    "base_model" => material_keys.first().copied(), "reason" => reason.as_str());
                return None;
            }
        }
    };
    let skin = {
        let _scope = perf::span!("present_pose_matrices", "iw4l.render");
        dobj.skin_matrices(&world)
    };
    Some(skin)
}

pub fn pose_script_dobj_with_materials(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    skels: &[&asset_model::ModelSkel],
    material_keys: &[&str],
    dobj: &xmodel_runtime::DObj,
    request: &xmodel_runtime::DObjPoseRequest,
    lod_view: Option<DObjLodView<'_>>,
    skin_entries: &[dpvs_iw4::SceneEntSkinEntry],
) -> Option<(Vec<PosedModelSurface>, Vec<Option<assets::MaterialIndex>>)> {
    let skin = script_skin_matrices(dobj, request, material_keys)?;
    let mut surfaces = Vec::new();
    let mut materials = Vec::new();
    for (model, skel) in skels.iter().enumerate() {
        let Some(lod) = submodel_camera_lod(skel, lod_view) else {
            continue;
        };
        if skel.surfaces_for_lod(lod).is_empty() {
            continue;
        }
        let base = dobj.models.get(model)?.base;
        let posed = skin_model_filtered(
            skel,
            |bone| skin[base + bone],
            &[],
            |surface_index| {
                dobj.surface_visible(
                    model,
                    &skel.surface_part_bits[surface_index],
                    &request.hide_part_bits,
                ) && dpvs_iw4::SceneEntSkinEntry::stream_draws(
                    skin_entries,
                    model as u16,
                    lod_local_surface(skel, lod, surface_index) as u16,
                )
            },
            |surface_index| {
                stream_lod_surface_rigid(skel, lod, skin_entries, model as u16, surface_index)
            },
            lod,
        )?;
        let key = asset_world::MapXModelAssetKey(
            material_keys
                .get(model)
                .copied()
                .unwrap_or(&skel.name)
                .to_owned(),
        );
        let mut posed = posed;
        for surface in &mut posed {
            surface.model = model as u16;
        }
        for surface in &posed {
            materials.push(
                catalog.and_then(|catalog| catalog.surface_material(&key, surface.surface_index)),
            );
        }
        surfaces.extend(posed);
    }
    Some((surfaces, materials))
}

#[derive(Clone, Copy, Debug)]
pub struct DObjLodView<'a> {
    pub origin: [f32; 3],
    pub eye: Option<Vec3>,
    pub ramp: &'a LodRampArgs,
}

pub(crate) fn submodel_camera_lod(
    skel: &asset_model::ModelSkel,
    view: Option<DObjLodView<'_>>,
) -> Option<u8> {
    let Some(view) = view else {
        return Some(0);
    };
    smodel_camera_lod(skel.lod, view.origin, 1.0, view.eye, view.ramp)
}

fn lod_culled(
    skels: &[&asset_model::ModelSkel],
    origin: [f32; 3],
    eye: Option<[f32; 3]>,
    ramp: &LodRampArgs,
) -> bool {
    let Some(eye) = eye else {
        return false;
    };
    if skels.is_empty() {
        return false;
    }
    skels.iter().all(|skel| {
        smodel_camera_lod(skel.lod, origin, 1.0, Some(Vec3::from_array(eye)), ramp).is_none()
    })
}

fn publish_script_model_bolt_poses(
    scene: &render_scene::RenderSceneState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    let owners = &scene.script_models;
    let persist = &anim.script_model_dobjs;
    let xanims = assets.models.map(|t| &**t);
    let demand = &mut anim.script_model_bolt_demand;
    let dobj_poses = &mut anim.host_dobj_pose_frame;
    if demand.is_empty() {
        return;
    }
    let mut live = HashSet::new();
    for entry in owners.iter() {
        let owner = &entry.instance;
        let transform = &entry.pose;
        let Some(entnum) = owner.gentity_number.filter(|n| demand.contains(*n)) else {
            continue;
        };
        live.insert(entnum);
        let Some(slot) = owner
            .authority_owner
            .and_then(|owner| owner.script_model())
            .and_then(|id| persist.by_id.get(&id.to_wire()))
        else {
            continue;
        };
        let Ok(request) = owner.dobj_state.resolve_request(|name| {
            xanims
                .map(|state| &state.animations)?
                .0
                .clip(asset_core::FamilyId::IW4, name)
        }) else {
            continue;
        };
        let animated;
        let local = if let Some(bones) = slot.gaze.as_ref().and_then(|gaze| gaze.bones.as_deref()) {
            bones
        } else {
            let Ok(bones) = xmodel_runtime::pose_dobj(&slot.dobj, &request, Mat4::IDENTITY) else {
                continue;
            };
            animated = bones;
            &animated
        };
        let _ = dobj_poses.publish(u32::from(entnum), true, 0, transform.to_matrix(), local);
    }
    demand.retain(|entnum| live.contains(&entnum));
}

fn publish_script_model_dobjs(
    scene: &render_scene::RenderSceneState,
    anim: &mut crate::RenderAnimState,
    assets: crate::RenderAnimAssets<'_>,
) {
    let facts = &scene.world_present_facts;
    let owners = &scene.script_models;
    let persist = &mut anim.script_model_dobjs;
    let prepared = &anim.prepared_model_materials;
    let frame = &mut anim.script_model_dobj_frame;
    frame.clear();
    let Some(scene_models) = assets.scene_models.filter(|_| facts.spawned) else {
        return;
    };
    for entry in owners.iter() {
        let owner = &entry.instance;
        let visibility = &entry.visibility;
        if *visibility == SceneVisibility::Hidden {
            continue;
        }
        let (Some(id), Some(entity)) = (
            owner.authority_owner.and_then(|owner| owner.script_model()),
            owner.gentity_number,
        ) else {
            continue;
        };
        if collect_presented_models(&scene_models.0, &owner.dobj_state).is_some()
            && compose_or_reuse_script_dobj(
                persist,
                id.to_wire(),
                &scene_models.0,
                &owner.dobj_state,
                prepared,
            )
            .is_some()
        {
            frame.publish(id, entity, persist.by_id[&id.to_wire()].dobj.clone());
        }
    }
}
