use crate::scene::camera_state::{Projection, SceneVisibility};
use dpvs_iw4::{
    Bounds, DpvsPlanes, dyn_ent_cell_bits_len, dyn_ent_client_word_count, dyn_ent_in_cell,
    dyn_ent_primary_light_vis_word_count, filter_dyn_ent_into_cells,
    link_dyn_ent_primary_light_bit, unfilter_dyn_ent_from_cells,
    unlink_dyn_ent_from_primary_lights,
};
use frame::pose::LocalPose;
use glam::prelude::*;
use std::{collections::HashMap, sync::Arc};

use crate::presentation_anim::anim::body_frustum::AdmittedCellVis;
use crate::presentation_anim::anim::xmodel_pose::PosedModelSurface;
use crate::presentation_anim::occupancy::dyn_ent_phys;
use crate::presentation_anim::occupancy::script_model::DObjLodView;
use crate::presentation_anim::{
    DynEntOwnerDraw, XMODEL_OBJECT_ID_DYNENT_BASE, append_dynent_asset,
};
use crate::scene::{
    ActiveSceneCamera, DynAtPointLookup, FrustumSpec, ModelLightingOwner, PublishedCellVis,
    SmodelPassMaterial, WorldDpvsCells, WorldDynEntId, XModelSurfaceDraw,
    perspective_frustum_planes, smodel_camera_lod,
};

use super::item::{
    RigidDrawCacheKey, RigidDrawMeta, finish_rigid_frame_rows, pose_rigid_bind_dobj,
    request_rigid_lighting, rigid_caster_bound,
};

#[derive(Clone, Debug, Default)]
pub struct DynEntCellBits {
    pub word_count: usize,
    pub cell_count: usize,
    pub client_count: u32,
    pub bits: Vec<u32>,
}

impl DynEntCellBits {
    pub fn is_ready(&self) -> bool {
        self.word_count > 0
            && self.cell_count > 0
            && self.bits.len() == dyn_ent_cell_bits_len(self.word_count, self.cell_count)
    }

    pub fn ensure(&mut self, client_count: u32, cell_count: usize) -> bool {
        let word_count = dyn_ent_client_word_count(client_count);
        let len = dyn_ent_cell_bits_len(word_count, cell_count);
        if (
            self.word_count,
            self.cell_count,
            self.client_count,
            self.bits.len(),
        ) == (word_count, cell_count, client_count, len)
        {
            return false;
        }
        (self.word_count, self.cell_count, self.client_count) =
            (word_count, cell_count, client_count);
        self.bits = vec![0; len];
        true
    }
}

#[derive(Clone, Debug, Default)]
pub struct DynEntPrimaryLightVis {
    pub words: Vec<u32>,
    pub closest: Vec<u8>,
    pub sun_primary: u32,
    pub primary_count: u32,
}

#[derive(Clone, Debug, Default)]
pub struct DynEntBrushPrimaryLightVis {
    pub words: Vec<u32>,
    pub sun_primary: u32,
    pub primary_count: u32,
}

pub fn ensure_primary_light_words(
    words: &mut Vec<u32>,
    client_count: u32,
    sun: u32,
    primary_count: u32,
) {
    let n = dyn_ent_primary_light_vis_word_count(client_count, sun, primary_count);
    if words.len() != n {
        *words = vec![0; n];
    }
}

pub fn relink_dyn_ent_primary_lights(
    words: &mut [u32],
    closest: Option<&mut [u8]>,
    atpoint: &DynAtPointLookup,
    id: u32,
    bounds: Bounds,
    dead: bool,
) {
    let (sun, count) = (atpoint.sun_primary(), atpoint.primary_count());
    let closest_byte = if dead {
        unlink_dyn_ent_from_primary_lights(words, id, sun, count);
        0
    } else {
        atpoint.link_dyn_ent_primary(bounds.mid(), bounds.half(), |light, set| {
            link_dyn_ent_primary_light_bit(words, id, light, sun, count, set);
        })
    };
    if let Some(slot) = closest.and_then(|c| c.get_mut(id as usize)) {
        *slot = closest_byte;
    }
}

#[derive(Default)]
pub(crate) struct DynEntPoseProduct {
    assets: Vec<DynEntPosedAsset>,
    owners: Vec<DynEntPosedOwner>,
    asset_indices: HashMap<asset_world::MapXModelAssetKey, HashMap<Option<u8>, usize>>,
    metadata: HashMap<WorldDynEntId, DynEntMetadata>,
    last_catalog_rev: Option<u64>,
}

struct DynEntPosedAsset {
    key: asset_world::MapXModelAssetKey,
    camera_lod: Option<u8>,
    model: Arc<str>,
    surfaces: Vec<PosedModelSurface>,
    authored: Vec<Option<assets::MaterialIndex>>,
}

#[derive(Clone, Copy, PartialEq)]
struct DynEntPosedOwner {
    entity: WorldDynEntId,
    asset_index: usize,
    world_from_local: Mat4,
    lighting_origin: [f32; 3],
    camera_hidden: bool,
    radius: Option<f32>,
}

struct DynEntMetadata {
    key: asset_world::MapXModelAssetKey,
    pose: LocalPose,
    matrix: Mat4,
    radius: Option<f32>,
    bounds: Bounds,
    lod: Option<asset_model::ModelLodSelector>,
}

#[derive(Default)]
pub(crate) struct DynEntDrawLocals {
    cache: RigidDrawCacheKey,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<DynEntOwnerDraw>,
    previous_owners: Vec<DynEntPosedOwner>,
    owner_surfaces: Vec<usize>,
    packed_indices: Vec<Option<usize>>,
    pub(crate) camera_hidden_objects: std::collections::HashSet<u16>,
}

pub fn run_dyn_ent_draw(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    refresh_dynent_metadata(
        &mut scene.dyn_ents,
        &anim.dyn_ent_phys_world,
        &mut anim.dyn_ent_pose_product,
        assets,
    );
    link_dyn_ent_cells(scene, anim);
    cull_dyn_ent_cell_models(scene, anim);
    pose_dyn_ents(scene, anim, assets);
    append_dynent_draws(scene, anim, assets);
}

pub use dyn_ent_phys::{DynEntPhysClip, DynEntPhysImpulse, DynEntPhysWorld};

pub fn sphere_behind_frustum(origin: [f32; 3], radius: f32, planes: &[[f32; 4]]) -> bool {
    crate::scene::XModelCasterBound { origin, radius }.outside(planes)
}

pub fn fpv_frustum_planes(camera: &ActiveSceneCamera) -> Vec<[f32; 4]> {
    let env_flag = |name| {
        matches!(
            std::env::var(name).as_deref(),
            Ok("1") | Ok("true") | Ok("yes")
        )
    };
    if env_flag("IW4L_NO_FRUSTUM") {
        return Vec::new();
    }
    let Some((
        cam_xf,
        Projection(crate::scene::camera_state::ProjectionState::Perspective(p)),
        camera,
    )) = camera.fpv_view()
    else {
        return Vec::new();
    };
    let mut aspect = p.aspect_ratio;
    if aspect < 1e-3
        && let Some(vw) = camera.logical_viewport_size()
        && vw.y > 0.0
    {
        aspect = vw.x / vw.y;
    }
    if aspect < 1e-3 {
        aspect = 16.0 / 9.0;
    }
    let (_, rot, _) = cam_xf.to_scale_rotation_translation();
    let mut planes = perspective_frustum_planes(FrustumSpec {
        eye: cam_xf.translation(),
        forward: rot * Vec3::NEG_Z,
        right: rot * Vec3::X,
        up: rot * Vec3::Y,
        fov_y_rad: p.fov,
        aspect,
        near: p.near,
        far: p.far,
    })
    .to_vec();
    if env_flag("IW4L_FRUSTUM_NEARFAR") {
        planes.truncate(2);
    }
    planes
}

fn xmodel_skel<'a>(
    catalog: Option<&'a asset_world::MapXModelSceneCatalog>,
    key: &asset_world::MapXModelAssetKey,
) -> Option<&'a asset_model::ModelSkel> {
    match catalog?.get(key) {
        Some(asset_world::MapXModelSceneAsset::Captured { skel, .. }) => Some(skel.as_ref()),
        Some(asset_world::MapXModelSceneAsset::Unavailable { .. }) | None => None,
    }
}

pub fn xmodel_radius(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    key: &asset_world::MapXModelAssetKey,
) -> f32 {
    xmodel_skel(catalog, key)
        .and_then(|s| s.radius)
        .unwrap_or(0.0)
}

pub fn xmodel_phys_hull(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    key: &asset_world::MapXModelAssetKey,
) -> ([f32; 3], [f32; 3]) {
    let radius = xmodel_radius(catalog, key).max(1.0);
    xmodel_skel(catalog, key)
        .and_then(|s| hull_from_bounds(s.bounds))
        .unwrap_or(([-radius; 3], [radius; 3]))
}

pub(crate) fn hull_from_bounds(
    bounds: Option<([f32; 3], [f32; 3])>,
) -> Option<([f32; 3], [f32; 3])> {
    let (mid, half) = bounds?;
    if !half.iter().all(|h| h.is_finite() && *h > 0.0) {
        return None;
    }
    Some((
        [mid[0] - half[0], mid[1] - half[1], mid[2] - half[2]],
        [mid[0] + half[0], mid[1] + half[1], mid[2] + half[2]],
    ))
}

pub(crate) fn dyn_ent_world_bounds(
    transform: &LocalPose,
    local: Option<([f32; 3], [f32; 3])>,
    radius: f32,
) -> Bounds {
    if let Some((mid, half)) = local
        && half.iter().all(|h| h.is_finite() && *h > 0.0)
    {
        let world_mid = transform.transform_point(Vec3::from_array(mid));
        let rot = Mat3::from_quat(transform.rotation);
        let world_half =
            rot.x_axis.abs() * half[0] + rot.y_axis.abs() * half[1] + rot.z_axis.abs() * half[2];
        return Bounds::from_mid_half(world_mid.to_array(), world_half.to_array());
    }
    Bounds::from_mid_half(transform.translation.to_array(), [radius.max(1.0); 3])
}

pub(crate) fn cell_admission_hides(
    dyn_ent_id: u32,
    membership: &DynEntCellBits,
    vis: AdmittedCellVis<'_>,
) -> bool {
    if !membership.is_ready() || vis.vis_all || vis.words.is_empty() || vis.cell_count == 0 {
        return false;
    }
    let last = vis.cell_count.min(membership.cell_count);
    !(0..last).any(|cell| {
        vis.contains(cell)
            && dyn_ent_in_cell(&membership.bits, membership.word_count, cell, dyn_ent_id)
    })
}

fn refresh_dynent_metadata(
    entries: &mut crate::scene::WorldDynEntStore,
    physics: &DynEntPhysWorld,
    product: &mut DynEntPoseProduct,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let rev = assets.scene_models.map(frame::Tracked::rev);
    let catalog_changed = rev != product.last_catalog_rev;
    if catalog_changed {
        product.last_catalog_rev = rev;
        product.assets.clear();
        product.asset_indices.clear();
        product.metadata.clear();
    }
    let catalog = assets.scene_models.map(|p| p.0.as_ref());
    for entry in entries.iter_mut() {
        if entry.instance.dead {
            entry.dirty |= product.metadata.remove(&entry.id).is_some() || catalog_changed;
            continue;
        }
        let cached = product.metadata.get(&entry.id);
        if !entry.dirty
            && !physics.is_awake(entry.id)
            && cached.is_some_and(|m| m.key == entry.instance.current_model && m.pose == entry.pose)
        {
            continue;
        }
        entry.dirty = true;
        let skel = xmodel_skel(catalog, &entry.instance.current_model);
        product.metadata.insert(
            entry.id,
            DynEntMetadata {
                key: entry.instance.current_model.clone(),
                pose: entry.pose,
                matrix: entry.pose.to_matrix(),
                radius: skel.and_then(|s| s.radius),
                bounds: dyn_ent_world_bounds(
                    &entry.pose,
                    skel.and_then(|s| s.bounds),
                    skel.and_then(|s| s.radius).unwrap_or(0.0),
                ),
                lod: skel.and_then(|s| s.lod),
            },
        );
    }
}

fn link_dyn_ent_cells(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
) {
    let cells = &scene.world_dpvs_cells;
    let atpoint = &scene.dyn_atpoint_lookup;
    let membership = &mut anim.dyn_ent_cell_bits;
    let vis = &mut anim.dyn_ent_primary_light_vis;
    if !cells.is_ready() {
        *membership = DynEntCellBits::default();
        *vis = DynEntPrimaryLightVis::default();
        return;
    }
    let dpvs = DpvsPlanes {
        planes: &cells.planes,
        nodes: &cells.nodes,
        cell_count: cells.cell_count as u32,
    };
    let client_count = scene
        .dyn_ents
        .iter()
        .map(|e| e.instance.index)
        .max()
        .map_or(0, |i| u32::from(i) + 1);
    let wiped = membership.ensure(client_count, cells.cell_count);
    (vis.sun_primary, vis.primary_count) = (atpoint.sun_primary(), atpoint.primary_count());
    ensure_primary_light_words(
        &mut vis.words,
        client_count,
        vis.sun_primary,
        vis.primary_count,
    );
    if vis.closest.len() != client_count as usize {
        vis.closest = vec![0; client_count as usize];
    }

    for entry in scene.dyn_ents.iter_mut() {
        if !wiped && !entry.dirty {
            continue;
        }
        let id = u32::from(entry.instance.index);
        let bounds = if entry.instance.dead {
            unfilter_dyn_ent_from_cells(
                &mut membership.bits,
                membership.word_count,
                membership.cell_count,
                id,
            );
            Bounds::from_mid_half([0.0; 3], [0.0; 3])
        } else {
            let bounds = anim.dyn_ent_pose_product.metadata[&entry.id].bounds;
            filter_dyn_ent_into_cells(
                &dpvs,
                bounds,
                &mut membership.bits,
                membership.word_count,
                id,
            );
            bounds
        };
        relink_dyn_ent_primary_lights(
            &mut vis.words,
            Some(vis.closest.as_mut_slice()),
            atpoint,
            id,
            bounds,
            entry.instance.dead,
        );
        entry.dirty = false;
    }
}

fn portal_dyn_ent_visible(
    vis: &PublishedCellVis,
    membership: &DynEntCellBits,
    cells: &WorldDpvsCells,
    id: u32,
    world: usize,
    origin: [f32; 3],
    radius: f32,
) -> Option<bool> {
    if vis.views.is_empty() {
        return None;
    }
    Some(vis.views.iter().any(|view| {
        if !view.shared && view.world != world {
            return false;
        }
        let local = AdmittedCellVis {
            words: &view.words,
            cell_count: view.cell_count,
            vis_all: view.vis_all,
        };
        !(world == 0 && cell_admission_hides(id, membership, local))
            && !sphere_behind_frustum(origin, radius, &view.planes)
            && (world == 0
                || cells.for_world(world).is_some_and(|native| {
                    view.admits_bounds(native, Bounds::from_mid_half(origin, [radius; 3]))
                }))
    }))
}

pub(super) fn portal_lod_eye(
    vis: &PublishedCellVis,
    world: usize,
    origin: [f32; 3],
    camera_eye: Option<[f32; 3]>,
) -> Option<[f32; 3]> {
    let dist = |eye: [f32; 3]| (Vec3::from_array(eye) - Vec3::from_array(origin)).length_squared();
    vis.views
        .iter()
        .filter(|v| v.shared || v.world == world)
        .min_by(|a, b| dist(a.eye).total_cmp(&dist(b.eye)))
        .map(|v| v.eye)
        .or(camera_eye)
}

fn cull_dyn_ent_cell_models(
    scene: &mut crate::scene::RenderSceneState,
    anim: &crate::presentation_anim::RenderAnimState,
) {
    let cell_vis = &scene.published_cell_vis;
    let membership = &anim.dyn_ent_cell_bits;
    let planes = fpv_frustum_planes(&scene.active_camera);
    let vis = AdmittedCellVis {
        words: &cell_vis.words,
        cell_count: cell_vis.cell_count,
        vis_all: cell_vis.vis_all,
    };
    for entry in scene.dyn_ents.iter_mut() {
        let inst = &entry.instance;
        if inst.dead {
            entry.visibility = SceneVisibility::Hidden;
            continue;
        }
        let origin = entry.pose.translation.to_array();
        let radius = anim
            .dyn_ent_pose_product
            .metadata
            .get(&entry.id)
            .and_then(|m| m.radius)
            .unwrap_or(0.0);
        let visible = portal_dyn_ent_visible(
            cell_vis,
            membership,
            &scene.world_dpvs_cells,
            u32::from(inst.index),
            inst.world.index(),
            origin,
            radius,
        )
        .unwrap_or_else(|| {
            !(cell_vis.world == 0 && cell_admission_hides(u32::from(inst.index), membership, vis))
                && !sphere_behind_frustum(origin, radius, &planes)
        });
        entry.visibility = if visible {
            SceneVisibility::Visible
        } else {
            SceneVisibility::Hidden
        };
    }
}

fn pose_dyn_ents(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let cell_vis = &scene.published_cell_vis;
    let prepared = &anim.prepared_model_materials;
    let product = &mut anim.dyn_ent_pose_product;
    product.owners.clear();
    let Some(catalog) = assets.scene_models.map(|p| p.0.as_ref()) else {
        product.assets.clear();
        return;
    };
    let camera_eye = scene
        .active_camera
        .fpv_view()
        .map(|(xf, _, _)| xf.translation().to_array());
    let skinned_ramp = scene.lod_ramp_skinned_dvar.args();
    for entry in scene.dyn_ents.iter() {
        let inst = &entry.instance;
        if inst.dead {
            continue;
        }
        let world = inst.world.index();
        let eye = portal_lod_eye(
            cell_vis,
            world,
            entry.pose.translation.to_array(),
            camera_eye,
        );
        let camera_hidden = entry.visibility == SceneVisibility::Hidden;
        if camera_hidden && world != cell_vis.world {
            continue;
        }
        let Some(meta) = product.metadata.get(&entry.id) else {
            continue;
        };
        let camera_lod = smodel_camera_lod(
            meta.lod,
            inst.lighting_origin,
            1.0,
            eye.map(Vec3::from_array),
            &skinned_ramp,
        );
        if eye.is_some() && camera_lod.is_none() {
            continue;
        }
        let asset_index = if let Some(index) = product
            .asset_indices
            .get(&inst.current_model)
            .and_then(|lods| lods.get(&camera_lod))
            .copied()
        {
            index
        } else {
            let Some(skel) = xmodel_skel(Some(catalog), &inst.current_model) else {
                continue;
            };
            let Some(dobj) = prepared.scene_dobj(&inst.current_model.0) else {
                continue;
            };
            let Some((surfaces, authored)) = pose_rigid_bind_dobj(
                Some(catalog),
                &[skel],
                &[inst.current_model.0.as_str()],
                dobj,
                inst.current_model.0.clone(),
                Some(DObjLodView {
                    origin: inst.lighting_origin,
                    eye: eye.map(Vec3::from_array),
                    ramp: &skinned_ramp,
                }),
                &[],
            ) else {
                continue;
            };
            let index = product.assets.len();
            product.assets.push(DynEntPosedAsset {
                key: inst.current_model.clone(),
                camera_lod,
                model: Arc::from(inst.current_model.0.as_str()),
                surfaces,
                authored,
            });
            product
                .asset_indices
                .entry(inst.current_model.clone())
                .or_default()
                .insert(camera_lod, index);
            index
        };
        product.owners.push(DynEntPosedOwner {
            entity: entry.id,
            asset_index,
            world_from_local: meta.matrix,
            lighting_origin: inst.lighting_origin,
            camera_hidden,
            radius: meta.radius,
        });
    }
}

fn append_dynent_draws(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let plan = &mut anim.dyn_ent_draw_plan;
    let locals = &mut anim.dyn_ent_draw_locals;
    let product = &anim.dyn_ent_pose_product;
    let model_materials = &anim.prepared_model_materials;
    if assets.scene_models.is_none()
        || scene.model_lighting_atlas.is_none()
        || !scene.world_present_facts.spawned
    {
        plan.publish_no_rows();
        locals.previous_owners.clear();
        return;
    }
    if locals.cache.check_reset(
        assets.scene_models.map(frame::Tracked::rev),
        scene.model_lighting_atlas.as_ref(),
        &scene.tess_materials,
    ) {
        plan.reset_keeping_revisions(true);
        locals.previous_owners.clear();
        locals.packed_indices.clear();
    }
    // Lighting slots are recycled by the world cache: every visible owner must
    // renew its request even when all geometry and transforms are retained.
    if locals.previous_owners.len() == product.owners.len()
        && locals
            .previous_owners
            .iter()
            .zip(&product.owners)
            .all(|(old, row)| old.entity == row.entity && old.asset_index == row.asset_index)
        && locals.owner_surfaces.len() == product.owners.len()
        && locals.owner_surfaces.iter().sum::<usize>() == plan.draws.len()
    {
        let mut start = 0;
        let mut changed = false;
        for ((row, previous), &count) in product
            .owners
            .iter()
            .zip(&mut locals.previous_owners)
            .zip(&locals.owner_surfaces)
        {
            if count == 0 {
                continue;
            }
            let rows = &mut plan.draws[start..start + count];
            if row.camera_hidden != previous.camera_hidden {
                if row.camera_hidden {
                    locals.camera_hidden_objects.insert(rows[0].object_id);
                } else {
                    locals.camera_hidden_objects.remove(&rows[0].object_id);
                }
                changed = true;
            }
            if row.world_from_local != previous.world_from_local || row.radius != previous.radius {
                let bound = rigid_caster_bound(
                    row.world_from_local.w_axis.truncate().to_array(),
                    row.radius,
                );
                for draw in rows.iter_mut() {
                    draw.world_from_local = row.world_from_local;
                    draw.caster_bound = bound;
                }
                changed = true;
            }
            if !row.camera_hidden {
                let request = request_rigid_lighting(
                    scene,
                    ModelLightingOwner::DynEnt(row.entity),
                    row.lighting_origin,
                    row.radius,
                );
                for draw in rows.iter_mut() {
                    draw.pending_lighting = Some(request);
                }
            } else if !previous.camera_hidden {
                for draw in rows.iter_mut() {
                    draw.pending_lighting = None;
                    draw.lighting_handle = 0;
                    draw.scene_light_index = 0;
                    draw.reflection_probe_index = 0;
                    draw.packed_lighting = None;
                }
            }
            *previous = *row;
            start += count;
        }
        if changed {
            plan.revisions.bump_draws();
            plan.revision = plan.revision.wrapping_add(1);
        }
        return;
    }
    locals.previous_owners.clone_from(&product.owners);
    locals.owner_surfaces.clear();
    locals.camera_hidden_objects.clear();
    locals.packed_indices.resize(product.assets.len(), None);
    let tess_catalog = std::sync::Arc::clone(scene.tess_materials.catalog());
    locals.draws.clear();
    locals.owners.clear();

    let mut drawn = 0u16;

    for row in &product.owners {
        let posed = &product.assets[row.asset_index];
        locals.owner_surfaces.push(0);
        if locals.packed_indices[row.asset_index].is_none() {
            let materials: Vec<Option<SmodelPassMaterial>> = posed
                .surfaces
                .iter()
                .zip(posed.authored.iter().copied())
                .map(|(_, authored)| model_materials.authored(&tess_catalog, authored?).cloned())
                .collect();
            if materials.iter().all(Option::is_none) {
                locals.previous_owners.clear();
                continue;
            }
            let index = plan.assets.len();
            append_dynent_asset(
                plan,
                posed.key.clone(),
                posed.camera_lod,
                &posed.surfaces,
                &materials,
            );
            locals.packed_indices[row.asset_index] = Some(index);
        }
        let surfaces_idx =
            &plan.assets[locals.packed_indices[row.asset_index].expect("packed asset")].surfaces;
        if surfaces_idx.is_empty() {
            continue;
        }
        *locals.owner_surfaces.last_mut().unwrap() = surfaces_idx.len();
        let pending_lighting = (!row.camera_hidden).then(|| {
            request_rigid_lighting(
                scene,
                ModelLightingOwner::DynEnt(row.entity),
                row.lighting_origin,
                row.radius,
            )
        });
        let object_id = XMODEL_OBJECT_ID_DYNENT_BASE.saturating_add(drawn);
        drawn = drawn.saturating_add(1);
        if row.camera_hidden {
            locals.camera_hidden_objects.insert(object_id);
        }
        locals.owners.push(DynEntOwnerDraw {
            object_id,
            model: Arc::clone(&posed.model),
        });
        RigidDrawMeta {
            world_from_local: row.world_from_local,
            pending_lighting,
            object_id,
            scene_entnum: None,
            caster_bound: rigid_caster_bound(
                row.world_from_local.w_axis.truncate().to_array(),
                row.radius,
            ),
        }
        .push_surfaces(&mut locals.draws, surfaces_idx.iter().copied());
    }
    finish_rigid_frame_rows(plan, &mut locals.draws, &mut locals.owners);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resting_metadata_tracks_pose_and_death() {
        let mut product = DynEntPoseProduct::default();
        let physics = DynEntPhysWorld::default();
        let mut entries = crate::scene::WorldDynEntStore::default();
        let assets = crate::presentation_anim::RenderAnimAssets::default();
        let id = entries.push(
            crate::scene::WorldDynEntInstance {
                world: asset_core::atlas::WorldId(0),
                index: 0,
                ty: asset_world::DynEntType::Clutter,
                current_model: asset_world::MapXModelAssetKey("test".into()),
                transform: LocalPose::IDENTITY,
                lighting_origin: [0.; 3],
                phys_preset: None,
                health: 1,
                destroy_fx: None,
                dead: false,
            },
            LocalPose::IDENTITY,
            SceneVisibility::Visible,
        );
        refresh_dynent_metadata(&mut entries, &physics, &mut product, assets);
        assert_eq!(product.metadata[&id].matrix, Mat4::IDENTITY);
        entries.get_mut(id).unwrap().dirty = false;
        refresh_dynent_metadata(&mut entries, &physics, &mut product, assets);
        assert!(!entries.get(id).unwrap().dirty);

        let new_pose = LocalPose::from_translation(Vec3::new(5., 6., 7.));
        entries.get_mut(id).unwrap().pose = new_pose;
        refresh_dynent_metadata(&mut entries, &physics, &mut product, assets);
        assert!(entries.get(id).unwrap().dirty);
        assert_eq!(product.metadata[&id].matrix, new_pose.to_matrix());
        assert_eq!(product.metadata[&id].bounds.mid(), [5., 6., 7.]);

        entries.get_mut(id).unwrap().dirty = false;
        entries.get_mut(id).unwrap().instance.dead = true;
        refresh_dynent_metadata(&mut entries, &physics, &mut product, assets);
        assert!(entries.get(id).unwrap().dirty);
        assert!(!product.metadata.contains_key(&id));
    }
}
