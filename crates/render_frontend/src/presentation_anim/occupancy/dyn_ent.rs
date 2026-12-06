use dpvs_iw4::{
    Bounds, DpvsPlanes, dyn_ent_cell_bits_len, dyn_ent_client_word_count, dyn_ent_in_cell,
    dyn_ent_primary_light_vis_word_count, filter_dyn_ent_into_cells,
    link_dyn_ent_primary_light_bit, unfilter_dyn_ent_from_cells,
    unlink_dyn_ent_from_primary_lights,
};
use frame::pose::LocalPose;
use glam::prelude::*;
use crate::scene::camera_state::Projection;
use crate::scene::camera_state::SceneVisibility;

use crate::presentation_anim::anim::body_frustum::AdmittedCellVis;
use crate::presentation_anim::anim::xmodel_pose::PosedModelSurface;
use crate::presentation_anim::lighting_box_half;
use crate::presentation_anim::occupancy::dyn_ent_phys;
use crate::presentation_anim::occupancy::script_model::{DObjLodView, pose_script_dobj_with_materials};
use crate::presentation_anim::{
    DynEntDrawPlan, DynEntOwnerDraw, XMODEL_OBJECT_ID_DYNENT_BASE, append_dynent_asset,
    stamp_plan_geometry,
};
use anim_iw4::DOBJ_RADIUS_PARENT_ROOT;
use crate::scene::{
    ActiveSceneCamera, DynAtPointLookup, FrustumSpec, ModelLightingOwner, ModelLightingRequest,
    PublishedCellVis, WorldDpvsCells, WorldDynEntId, WorldDynEntInstance, XModelColourRefusal,
    XModelSurfaceDraw, perspective_frustum_planes,
};
use crate::scene::{SmodelPassMaterial, smodel_camera_lod};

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
        if self.word_count == word_count
            && self.cell_count == cell_count
            && self.client_count == client_count
            && self.bits.len() == len
        {
            return false;
        }
        self.word_count = word_count;
        self.cell_count = cell_count;
        self.client_count = client_count;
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
    let sun = atpoint.sun_primary();
    let count = atpoint.primary_count();
    if dead {
        unlink_dyn_ent_from_primary_lights(words, id, sun, count);
        if let Some(slot) = closest.and_then(|c| c.get_mut(id as usize)) {
            *slot = 0;
        }
        return;
    }
    let closest_byte = atpoint.link_dyn_ent_primary(bounds.mid(), bounds.half(), |light, set| {
        link_dyn_ent_primary_light_bit(words, id, light, sun, count, set);
    });
    if let Some(slot) = closest.and_then(|c| c.get_mut(id as usize)) {
        *slot = closest_byte;
    }
}

#[derive(Default)]
pub(crate) struct DynEntPoseProduct {
    assets: Vec<DynEntPosedAsset>,
    owners: Vec<DynEntPosedOwner>,
    last_catalog_rev: Option<u64>,
}

struct DynEntPosedAsset {
    key: asset_world::MapXModelAssetKey,
    camera_lod: Option<u8>,
    surfaces: Vec<PosedModelSurface>,
    authored: Vec<Option<assets::MaterialIndex>>,
}

struct DynEntPosedOwner {
    entity: WorldDynEntId,
    asset_index: usize,
    model: String,
    world_from_local: Mat4,
    lighting_origin: [f32; 3],
    camera_hidden: bool,
    radius: Option<f32>,
}

impl DynEntPoseProduct {
    fn asset_index(
        &self,
        key: &asset_world::MapXModelAssetKey,
        camera_lod: Option<u8>,
    ) -> Option<usize> {
        self.assets
            .iter()
            .position(|asset| &asset.key == key && asset.camera_lod == camera_lod)
    }
}

pub fn run_dyn_ent_draw(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    link_dyn_ent_cells(scene, anim, assets);
    cull_dyn_ent_cell_models(scene, anim, assets);
    pose_dyn_ents(scene, anim, assets);
    append_dynent_draws(scene, anim, assets);
}

pub use dyn_ent_phys::{DynEntPhysClip, DynEntPhysImpulse, DynEntPhysWorld};

pub fn sphere_behind_frustum(origin: [f32; 3], radius: f32, planes: &[[f32; 4]]) -> bool {
    crate::scene::XModelCasterBound { origin, radius }.outside(planes)
}

pub fn fpv_frustum_planes(camera: &ActiveSceneCamera) -> Vec<[f32; 4]> {
    if matches!(
        std::env::var("IW4L_NO_FRUSTUM").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    ) {
        return Vec::new();
    }
    let Some((cam_xf, projection, camera)) = camera.fpv_view() else {
        return Vec::new();
    };
    let (fov, near, far, mut aspect) = match projection {
        Projection(crate::scene::camera_state::ProjectionState::Perspective(p)) => {
            (p.fov, p.near, p.far, p.aspect_ratio)
        }
        Projection(crate::scene::camera_state::ProjectionState::Orthographic(_)) => {
            return Vec::new();
        }
    };
    if aspect < 1e-3
        && let Some(vw) = camera.logical_viewport_size()
        && vw.y > 0.0
    {
        aspect = vw.x / vw.y;
    }
    if aspect < 1e-3 {
        aspect = 16.0 / 9.0;
    }
    let (_scale, rot, _) = cam_xf.to_scale_rotation_translation();
    let mut planes = perspective_frustum_planes(FrustumSpec {
        eye: cam_xf.translation(),
        forward: rot * Vec3::NEG_Z,
        right: rot * Vec3::X,
        up: rot * Vec3::Y,
        fov_y_rad: fov,
        aspect,
        near,
        far,
    })
    .to_vec();
    if matches!(
        std::env::var("IW4L_FRUSTUM_NEARFAR").as_deref(),
        Ok("1") | Ok("true") | Ok("yes")
    ) {
        planes.truncate(2);
    }
    planes
}

pub fn xmodel_radius(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    key: &asset_world::MapXModelAssetKey,
) -> f32 {
    let Some(catalog) = catalog else {
        return 0.0;
    };
    match catalog.get(key) {
        Some(asset_world::MapXModelSceneAsset::Captured { skel, .. }) => skel.radius.unwrap_or(0.0),
        Some(asset_world::MapXModelSceneAsset::Unavailable { .. }) | None => 0.0,
    }
}

pub fn xmodel_phys_hull(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    key: &asset_world::MapXModelAssetKey,
) -> ([f32; 3], [f32; 3]) {
    let radius = xmodel_radius(catalog, key).max(1.0);
    let fallback = ([-radius; 3], [radius; 3]);
    let Some(catalog) = catalog else {
        return fallback;
    };
    match catalog.get(key) {
        Some(asset_world::MapXModelSceneAsset::Captured { skel, .. }) => {
            hull_from_bounds(skel.bounds).unwrap_or(fallback)
        }
        Some(asset_world::MapXModelSceneAsset::Unavailable { .. }) | None => fallback,
    }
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

fn xmodel_local_bounds(
    catalog: Option<&asset_world::MapXModelSceneCatalog>,
    key: &asset_world::MapXModelAssetKey,
) -> Option<([f32; 3], [f32; 3])> {
    let catalog = catalog?;
    match catalog.get(key) {
        Some(asset_world::MapXModelSceneAsset::Captured { skel, .. }) => skel.bounds,
        Some(asset_world::MapXModelSceneAsset::Unavailable { .. }) | None => None,
    }
}

pub(crate) fn dyn_ent_world_bounds(
    transform: &LocalPose,
    local: Option<([f32; 3], [f32; 3])>,
    radius: f32,
) -> Bounds {
    if let Some((mid, half)) = local
        && half.iter().all(|h| h.is_finite() && *h > 0.0)
    {
        return transform_local_bounds(transform, mid, half);
    }
    Bounds::from_mid_half(transform.translation.to_array(), [radius.max(1.0); 3])
}

fn transform_local_bounds(
    transform: &LocalPose,
    local_mid: [f32; 3],
    local_half: [f32; 3],
) -> Bounds {
    let world_mid = transform.transform_point(Vec3::from_array(local_mid));
    let rot = Mat3::from_quat(transform.rotation);
    let world_half = rot.x_axis.abs() * local_half[0]
        + rot.y_axis.abs() * local_half[1]
        + rot.z_axis.abs() * local_half[2];
    Bounds::from_mid_half(world_mid.to_array(), world_half.to_array())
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
    for cell in 0..last {
        if vis.contains(cell)
            && dyn_ent_in_cell(&membership.bits, membership.word_count, cell, dyn_ent_id)
        {
            return false;
        }
    }
    true
}

fn admitted_vis(vis: &PublishedCellVis) -> AdmittedCellVis<'_> {
    AdmittedCellVis {
        words: &vis.words,
        cell_count: vis.cell_count,
        vis_all: vis.vis_all,
    }
}

fn link_dyn_ent_cells(
    scene: &mut crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let cells = &scene.world_dpvs_cells;
    let atpoint = &scene.dyn_atpoint_lookup;
    let membership = &mut anim.dyn_ent_cell_bits;
    let vis = &mut anim.dyn_ent_primary_light_vis;
    let instances = &mut scene.dyn_ents;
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
    let catalog = assets.scene_models.map(|prepared| prepared.0.as_ref());
    let client_count = instances
        .iter()
        .map(|entry| entry.instance.index)
        .max()
        .map(|index| u32::from(index) + 1)
        .unwrap_or(0);
    let wiped = membership.ensure(client_count, cells.cell_count);
    vis.sun_primary = atpoint.sun_primary();
    vis.primary_count = atpoint.primary_count();
    let sun = vis.sun_primary;
    let primary_count = vis.primary_count;
    ensure_primary_light_words(&mut vis.words, client_count, sun, primary_count);
    if vis.closest.len() != client_count as usize {
        vis.closest = vec![0; client_count as usize];
    }

    let relink = |membership: &mut DynEntCellBits,
                  vis: &mut DynEntPrimaryLightVis,
                  inst: &WorldDynEntInstance,
                  transform: &LocalPose| {
        let id = u32::from(inst.index);
        if inst.dead {
            unfilter_dyn_ent_from_cells(
                &mut membership.bits,
                membership.word_count,
                membership.cell_count,
                id,
            );
            relink_dyn_ent_primary_lights(
                &mut vis.words,
                Some(vis.closest.as_mut_slice()),
                &atpoint,
                id,
                Bounds::from_mid_half([0.0; 3], [0.0; 3]),
                true,
            );
            return;
        }
        let radius = xmodel_radius(catalog, &inst.current_model);
        let bounds = dyn_ent_world_bounds(
            transform,
            xmodel_local_bounds(catalog, &inst.current_model),
            radius,
        );
        filter_dyn_ent_into_cells(
            &dpvs,
            bounds,
            &mut membership.bits,
            membership.word_count,
            id,
        );
        relink_dyn_ent_primary_lights(
            &mut vis.words,
            Some(vis.closest.as_mut_slice()),
            &atpoint,
            id,
            bounds,
            false,
        );
    };

    if wiped {
        for entry in instances.iter_mut() {
            relink(membership, vis, &entry.instance, &entry.pose);
            entry.dirty = false;
        }
        return;
    }
    for entry in instances.iter_mut() {
        if entry.dirty {
            relink(membership, vis, &entry.instance, &entry.pose);
            entry.dirty = false;
        }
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
        // The current catalog's membership is authored in host-world cells.
        let cell_hidden = world == 0 && cell_admission_hides(id, membership, local);
        !cell_hidden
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
    let distance =
        |eye: [f32; 3]| (Vec3::from_array(eye) - Vec3::from_array(origin)).length_squared();
    vis.views
        .iter()
        .filter(|view| view.shared || view.world == world)
        .min_by(|a, b| distance(a.eye).total_cmp(&distance(b.eye)))
        .map(|view| view.eye)
        .or(camera_eye)
}

fn cull_dyn_ent_cell_models(
    scene: &mut crate::scene::RenderSceneState,
    anim: &crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let cameras = &scene.active_camera;
    let cell_vis = &scene.published_cell_vis;
    let membership = &anim.dyn_ent_cell_bits;
    let cells = &scene.world_dpvs_cells;
    let instances = &mut scene.dyn_ents;
    let planes = fpv_frustum_planes(cameras);
    let vis = admitted_vis(cell_vis);
    let catalog = assets.scene_models.map(|prepared| prepared.0.as_ref());
    for entry in instances.iter_mut() {
        let inst = &entry.instance;
        let transform = &entry.pose;
        let visibility = &mut entry.visibility;
        if inst.dead {
            *visibility = SceneVisibility::Hidden;
            continue;
        }
        let (world, placed) = (inst.world.index(), *transform);
        let origin = placed.translation.to_array();
        let radius = xmodel_radius(catalog, &inst.current_model);
        let culled = !portal_dyn_ent_visible(
            cell_vis,
            membership,
            cells,
            u32::from(inst.index),
            world,
            origin,
            radius,
        )
        .unwrap_or_else(|| {
            !(cell_vis.world == 0 && cell_admission_hides(u32::from(inst.index), membership, vis))
                && !sphere_behind_frustum(origin, radius, &planes)
        });
        if culled {
            *visibility = SceneVisibility::Hidden;
        } else {
            *visibility = SceneVisibility::Visible;
        }
    }
}

fn pose_dyn_ents(
    scene: &crate::scene::RenderSceneState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    assets: crate::presentation_anim::RenderAnimAssets<'_>,
) {
    let cell_vis = &scene.published_cell_vis;
    let instances = &scene.dyn_ents;
    let cameras = &scene.active_camera;
    let lod_skinned = &scene.lod_ramp_skinned_dvar;
    let prepared = &anim.prepared_model_materials;
    let product = &mut anim.dyn_ent_pose_product;
    product.owners.clear();
    let catalog_rev = assets.scene_models.map(frame::Tracked::rev);
    if catalog_rev != product.last_catalog_rev {
        product.last_catalog_rev = catalog_rev;
        product.assets.clear();
    }
    let Some(catalog) = assets.scene_models.map(|prepared| prepared.0.as_ref()) else {
        product.assets.clear();
        return;
    };
    let camera_eye = cameras
        .fpv_view()
        .map(|(xf, _, _)| xf.translation().to_array());
    let skinned_ramp = lod_skinned.args();
    for entry in instances.iter() {
        let entity = entry.id;
        let inst = &entry.instance;
        let transform = &entry.pose;
        let visibility = &entry.visibility;
        if inst.dead {
            continue;
        }

        let (world, placed) = (inst.world.index(), *transform);
        let eye = portal_lod_eye(&cell_vis, world, placed.translation.to_array(), camera_eye);
        let camera_hidden = *visibility == SceneVisibility::Hidden;
        // Foreign offscreen objects neither draw in a view nor cast into the
        // root sun map (R2). Keep hidden camera-world objects for sun casters.
        if camera_hidden && world != cell_vis.world {
            continue;
        }
        let skel = match catalog.get(&inst.current_model) {
            Some(asset_world::MapXModelSceneAsset::Captured { skel, .. }) => skel.as_ref(),
            Some(asset_world::MapXModelSceneAsset::Unavailable { .. }) | None => {
                continue;
            }
        };

        let camera_lod = smodel_camera_lod(
            skel.lod,
            inst.lighting_origin,
            1.0,
            eye.map(Vec3::from_array),
            &skinned_ramp,
        );
        if eye.is_some() && camera_lod.is_none() {
            continue;
        }
        let asset_index = if let Some(index) = product.asset_index(&inst.current_model, camera_lod)
        {
            index
        } else {
            let Some(dobj) = prepared.scene_dobj(&inst.current_model.0) else {
                continue;
            };
            let dobj_state =
                xmodel_runtime::DObjSemanticState::bind_pose(inst.current_model.0.clone(), 1, 1);
            let Ok(request) = dobj_state.resolve_request(|_| None) else {
                continue;
            };
            let Some((surfaces, authored)) = pose_script_dobj_with_materials(
                Some(catalog),
                &[skel],
                &[inst.current_model.0.as_str()],
                dobj,
                &request,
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
                surfaces,
                authored,
            });
            index
        };
        product.owners.push(DynEntPosedOwner {
            entity,
            asset_index,
            model: inst.current_model.0.clone(),
            world_from_local: placed.to_matrix(),
            lighting_origin: inst.lighting_origin,
            camera_hidden,
            radius: skel.radius,
        });
    }
}

#[derive(Default)]
pub(crate) struct DynEntDrawLocals {
    last_catalog_rev: Option<u64>,
    last_atlas: Option<crate::scene::TextureHandle>,
    last_tess_rev: Option<u64>,
    last_material_generation: Option<render_material::MaterialGenerationId>,
    draws: Vec<XModelSurfaceDraw>,
    owners: Vec<DynEntOwnerDraw>,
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
    let atlas_ref = scene.model_lighting_atlas.as_ref();
    let facts = &scene.world_present_facts;
    if assets.scene_models.is_none() || atlas_ref.is_none() || !facts.spawned {
        plan.publish_no_rows();
        return;
    }
    let catalog_rev = assets.scene_models.map(frame::Tracked::rev);
    let atlas_id = atlas_ref.map(|a| a.image.clone());
    let tess_rev = Some(scene.tess_materials.rev());
    let catalog_changed = locals.last_catalog_rev != catalog_rev;
    let atlas_changed = locals.last_atlas != atlas_id;
    let tess_changed = locals.last_tess_rev != tess_rev;
    locals.last_catalog_rev = catalog_rev;
    locals.last_atlas = atlas_id;
    locals.last_tess_rev = tess_rev;
    let tess = &*scene.tess_materials;
    let tess_catalog = std::sync::Arc::clone(tess.catalog());
    let material_generation = tess.catalog().generation_id();
    let catalog_reset = catalog_changed
        || atlas_changed
        || tess_changed
        || locals.last_material_generation != Some(material_generation);
    if catalog_reset {
        let (revision, generation) = (plan.revision, plan.generation);
        *plan = DynEntDrawPlan::default();
        plan.revision = revision;
        plan.generation = generation;
        locals.last_material_generation = Some(material_generation);
    }
    locals.draws.clear();
    locals.owners.clear();

    let mut drawn = 0u16;
    let mut packed_assets: Vec<Option<Vec<(u32, u32)>>> = vec![None; product.assets.len()];

    for row in &product.owners {
        let posed = &product.assets[row.asset_index];
        let surfaces_idx = if let Some(asset) = plan.asset(&posed.key, posed.camera_lod) {
            asset.surfaces.clone()
        } else if let Some(surfaces) = packed_assets[row.asset_index].as_ref() {
            surfaces.clone()
        } else {
            let materials: Vec<Option<SmodelPassMaterial>> = posed
                .surfaces
                .iter()
                .zip(posed.authored.iter().copied())
                .map(|(_surface, authored)| {
                    model_materials.authored(&tess_catalog, authored?).cloned()
                })
                .collect();
            if materials.iter().all(Option::is_none) {
                continue;
            }
            let surfaces = append_dynent_asset(
                plan,
                posed.key.clone(),
                posed.camera_lod,
                &posed.surfaces,
                &materials,
            );
            packed_assets[row.asset_index] = Some(surfaces.clone());
            surfaces
        };
        if surfaces_idx.is_empty() {
            continue;
        }
        let box_half = row
            .radius
            .and_then(|radius| lighting_box_half(&[radius], &[DOBJ_RADIUS_PARENT_ROOT]));
        let lookup_fallback = scene
            .dyn_atpoint_lookup
            .fallback(row.lighting_origin, box_half);
        let pending_lighting = (!row.camera_hidden).then(|| {
            scene.model_lighting_requests.request(ModelLightingRequest {
                owner: ModelLightingOwner::DynEnt(row.entity),
                origin: row.lighting_origin,
                lookup_fallback,
                hero_lighting: false,
                less_frequent_lighting: false,
            })
        });
        let caster_bound = row.radius.map(|radius| crate::scene::XModelCasterBound {
            origin: row.world_from_local.w_axis.truncate().to_array(),
            radius: radius.max(1.0),
        });
        let object_id = XMODEL_OBJECT_ID_DYNENT_BASE.saturating_add(drawn);
        drawn = drawn.saturating_add(1);
        locals.owners.push(DynEntOwnerDraw {
            object_id,
            model: row.model.clone(),
        });
        for (surface, material) in surfaces_idx {
            locals.draws.push(XModelSurfaceDraw {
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
                scene_entnum: None,
                body_client: None,
                caster_bound,
            });
        }
    }
    if !locals.draws.is_empty() {
        let topology = plan.rows.topology();
        let rev = plan.revision;
        plan.revision = stamp_plan_geometry(&mut plan.revisions, rev, topology);
    }
    plan.publish_frame_rows(&mut locals.draws, &mut locals.owners);
}
