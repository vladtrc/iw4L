use frame::collections::{HashMap, HashSet};
use glam::prelude::*;
use lighting_iw4::{
    GFX_LIGHT_TYPE_SPOT, SPOT_SHADOW_ENT_MARK_LEN, SPOT_SHADOW_SCORE_LUMA,
    SPOT_SHADOW_SM_LIGHT_CAP, SpotShadowChooseDvars, SpotShadowHistory, SpotShadowableLight,
    set_used_bit, spot_shadow_choose, spot_shadow_dyn_brush_tess_admits,
    spot_shadow_dyn_brush_vis_bit_index, spot_shadow_emit_frontend, spot_shadow_fill_occupancy,
    spot_shadow_fill_scene_dobj_vis, spot_shadow_fill_scene_model_vis,
    spot_shadow_filter_smodel_ids, spot_shadow_link_dyn_brush_vis, spot_shadow_link_entity,
    spot_shadow_primary_vis_bit, spot_shadow_primary_vis_word_count, spot_shadow_tess_bsp_surfs,
    spot_shadow_tess_scene_dobj_indices, spot_shadow_tess_scene_model_indices,
    spot_shadow_walk_casters, spot_shadow_xmodel_is_caster,
};
use render_gpu::contracts::ShadowGeometryStreams;
pub use render_gpu::contracts::SpotShadowFrameSlot;
use std::ops::Range;
use std::sync::Arc;

use super::retained_list::{RetainedDrawItem, RetainedDrawKind, StaticDrawLane};
use super::tess::smodel::{LodRampArgs, SmodelGpuPlan, smodel_camera_lod};
use super::tess::xmodel::{XModelDrawPlan, XModelSurfaceDraw};
use crate::build_shadow_geometry;
use crate::prepare::scene::gfx_scene::SpotShadowSceneOccupancy;
use crate::prepare::scene::view_parms::PreparedSceneView;
use crate::prepare::scene::world::WorldScene;
use dpvs_iw4::smodel_cull_dist_hides;

#[derive(Clone, Debug, Default)]
pub struct SpotShadowCasterPlan {
    pub history: SpotShadowHistory,
    pub packed: Vec<ShadowGeometryStreams>,
    emitted: Vec<lighting_iw4::SpotShadowEmittedSlot>,
    input_ranges: Vec<Range<usize>>,
    pub items: Vec<RetainedDrawItem>,
    pub marked_n: u32,
}

fn remap_sidecar<T>(
    entries: &mut Vec<T>,
    indices: &mut Vec<u32>,
    input: &Range<usize>,
    compact: &[u32],
) {
    assert_eq!(entries.len(), indices.len());
    for index in indices.iter_mut() {
        let local = usize::try_from(*index).expect("spot packed provenance fits usize");
        let source = input
            .start
            .checked_add(local)
            .filter(|&source| source < input.end)
            .expect("spot packed provenance belongs to its emitted slot");
        *index = *compact
            .get(source)
            .expect("spot product compaction covers every slot input");
    }
    let mut owners = indices.iter();
    entries.retain(|_| *owners.next().expect("entry has owner") != u32::MAX);
    indices.retain(|&owner| owner != u32::MAX);
}

impl SpotShadowCasterPlan {
    pub(crate) fn clear_frame(&mut self) {
        self.packed.clear();
        self.emitted.clear();
        self.input_ranges.clear();
        self.items.clear();
        self.marked_n = 0;
    }

    pub(crate) fn shadowed_light_indices(&self) -> Vec<u8> {
        self.emitted.iter().map(|slot| slot.light_index).collect()
    }

    pub(crate) fn receivers_by_light_index(
        &self,
    ) -> Vec<Option<render_gpu::contracts::SpotShadowReceiver>> {
        let mut out = Vec::new();
        for slot in &self.emitted {
            let Some(lookup) = slot.lookup else {
                continue;
            };
            let index = usize::from(slot.light_index);
            if out.len() <= index {
                out.resize(index + 1, None);
            }
            out[index] = Some(render_gpu::contracts::SpotShadowReceiver {
                lookup,
                pixel_adjust: slot.plan.pixel_adjust(),
            });
        }
        out
    }

    pub(crate) fn take_frame_slots(
        &mut self,
        compact: &[u32],
        previous: &[SpotShadowFrameSlot],
    ) -> Vec<SpotShadowFrameSlot> {
        assert_eq!(self.packed.len(), self.emitted.len());
        assert_eq!(self.packed.len(), self.input_ranges.len());
        let packed = std::mem::take(&mut self.packed);
        let emitted = std::mem::take(&mut self.emitted);
        let ranges = std::mem::take(&mut self.input_ranges);
        packed
            .into_iter()
            .zip(emitted)
            .zip(ranges)
            .enumerate()
            .map(|(i, ((mut packed, emitted), input))| {
                remap_sidecar(
                    &mut packed.world,
                    &mut packed.world_draw_indices,
                    &input,
                    compact,
                );
                remap_sidecar(
                    &mut packed.xmodel,
                    &mut packed.xmodel_draw_indices,
                    &input,
                    compact,
                );
                remap_sidecar(
                    &mut packed.smodel,
                    &mut packed.smodel_draw_indices,
                    &input,
                    compact,
                );
                remap_sidecar(
                    &mut packed.smodel_skinned,
                    &mut packed.smodel_skinned_draw_indices,
                    &input,
                    compact,
                );
                // The published slot owns the immutable packed geometry. Reuse
                // it only when the actual remapped streams agree, never on a
                // sidecar-only hash that can miss topology changes.
                let packed = previous
                    .get(i)
                    .filter(|held| {
                        held.emitted.slot_index == emitted.slot_index
                            && held.emitted.light_index == emitted.light_index
                            && same_shadow_streams(&held.packed, &packed)
                    })
                    .map_or_else(|| Arc::new(packed), |held| Arc::clone(&held.packed));
                SpotShadowFrameSlot { emitted, packed }
            })
            .collect()
    }
}

fn same_shadow_streams(a: &ShadowGeometryStreams, b: &ShadowGeometryStreams) -> bool {
    a.world == b.world
        && a.smodel == b.smodel
        && a.xmodel == b.xmodel
        && a.smodel_skinned == b.smodel_skinned
        && a.world_draw_indices == b.world_draw_indices
        && a.smodel_draw_indices == b.smodel_draw_indices
        && a.xmodel_draw_indices == b.xmodel_draw_indices
        && a.smodel_skinned_draw_indices == b.smodel_skinned_draw_indices
}

fn host_dvars(sun_sample_size_near: f32) -> SpotShadowChooseDvars {
    SpotShadowChooseDvars {
        spot_enable: true,
        spot_limit: 4,
        max_lights: 4,
        min_score: 0.0,
        fade_time: 1.0,
        eye_project_dist: 0.0,
        spot_project_frac: 0.0,
        quality_spot_shadow: false,
        spot_dist_cull: false,
        sun_sample_size_near,
    }
}

struct RetainedIdentityIndex<'a> {
    retained: &'a StaticDrawLane,
    xmodel: HashMap<(u32, u16), &'a RetainedDrawItem>,
}

impl<'a> RetainedIdentityIndex<'a> {
    fn with_xmodels(retained: &'a StaticDrawLane, xmodel_retained: &'a [RetainedDrawItem]) -> Self {
        let mut xmodel = HashMap::default();
        for item in xmodel_retained {
            if let RetainedDrawKind::XModel { surface, .. } = item.kind {
                let object_id = dpvs_iw4::GfxDrawSurf::from_packed(item.key).object_id();
                xmodel.entry((surface, object_id)).or_insert(item);
            }
        }
        Self { retained, xmodel }
    }

    fn smodel(&self, placement: u32, lod: u8, surface: u32) -> Option<RetainedDrawItem> {
        self.retained.smodel_owner(placement, lod, surface)
    }

    fn world(&self, surf: u16) -> Option<&'a RetainedDrawItem> {
        self.retained.world_owner(surf)
    }

    fn xmodel(&self, surface: u32, object_id: u16) -> Option<&'a RetainedDrawItem> {
        self.xmodel.get(&(surface, object_id)).copied()
    }
}

fn retained_xmodel_for_marked_in(
    mark_row: &[u8],
    plan_draws: &[XModelSurfaceDraw],
    index: &RetainedIdentityIndex<'_>,
) -> Vec<RetainedDrawItem> {
    let mut out = Vec::new();
    if index.xmodel.is_empty() {
        return out;
    }
    for draw in plan_draws {
        if !spot_shadow_xmodel_is_caster(mark_row, draw.scene_entnum) {
            continue;
        }
        if let Some(&item) = index.xmodel(draw.surface, draw.object_id) {
            out.push(item);
        }
    }
    out
}

fn retained_smodel_for_lod_in(
    ids: &[u16],
    index: &RetainedIdentityIndex<'_>,
    plan: Option<&SmodelGpuPlan>,
    eye: Vec3,
    ramp: &LodRampArgs,
    camera_vis: &[u8],
    authored: Option<(&[dpvs_iw4::Bounds], &[[f32; 4]])>,
) -> Vec<RetainedDrawItem> {
    let Some(plan) = plan else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &want in ids {
        let Some(placement) = plan.placements.get(usize::from(want)) else {
            continue;
        };
        let slot = placement.lighting_slot.unwrap_or(usize::from(want));
        // The broad camera candidate index no longer implies CPU camera admission.
        if !camera_vis.is_empty() && camera_vis.get(slot).copied().unwrap_or(0) == 0 {
            continue;
        }
        if let Some((bounds, planes)) = authored
            && bounds
                .get(slot)
                .is_some_and(|&b| dpvs_iw4::bounds_culled(b, planes))
        {
            continue;
        }
        let Some(mesh) = plan.meshes.get(placement.mesh) else {
            continue;
        };
        let Some(lod) =
            smodel_camera_lod(mesh.lod, placement.origin, placement.scale, Some(eye), ramp)
        else {
            continue;
        };
        let lod_surfs = mesh
            .surfaces_by_lod
            .get(usize::from(lod))
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        for &(surface, _) in lod_surfs {
            if let Some(item) = index.smodel(u32::from(want), lod, surface) {
                out.push(item);
            }
        }
    }
    out
}

fn retained_world_for_surfs(
    surfs: &[u16],
    index: &RetainedIdentityIndex<'_>,
) -> Vec<RetainedDrawItem> {
    let mut out = Vec::new();
    for &want in surfs {
        if let Some(&item) = index.world(want) {
            out.push(item);
        }
    }
    out
}

fn spot_lights(world: &WorldScene) -> Vec<SpotShadowableLight> {
    let n = world
        .primary_light_cull
        .len()
        .max(world.primary_light_pack.len());
    let mut lights = Vec::with_capacity(n);
    for i in 0..n {
        let cull = world.primary_light_cull.get(i);
        let pack = world.primary_light_pack.get(i);
        let light_type = cull
            .map(|c| c.light_type)
            .or_else(|| pack.map(|p| p.light_type))
            .unwrap_or(0);
        lights.push(SpotShadowableLight {
            can_use_shadow_map: light_type == GFX_LIGHT_TYPE_SPOT,
            color: pack.map(|p| p.color).unwrap_or([1.0; 3]),
            dir: cull.map(|c| c.direction).unwrap_or([0.0, 0.0, 1.0]),
            origin: cull.map(|c| c.origin).unwrap_or([0.0; 3]),
            radius: cull.map(|c| c.radius).unwrap_or(0.0),
            light_type,
            cos_half_fov_expanded: cull.map(|c| c.cos_half_fov_expanded).unwrap_or(0.0),
        });
    }
    lights
}

fn used_from_xmodel(draws: &[XModelSurfaceDraw]) -> [u32; 8] {
    let mut used = [0u32; 8];
    for draw in draws {
        set_used_bit(&mut used, u32::from(draw.scene_light_index));
    }
    used
}

fn used_from_shadow_geom_and_xmodel(world: &WorldScene, draws: &[XModelSurfaceDraw]) -> [u32; 8] {
    let mut used = used_from_xmodel(draws);
    for (i, geom) in world.shadow_geometry.iter().enumerate() {
        if !geom.surfaces.is_empty() || !geom.smodels.is_empty() {
            set_used_bit(&mut used, i as u32);
        }
    }
    used
}

#[expect(
    clippy::too_many_arguments,
    reason = "The shadow planner takes distinct immutable render owners at its assembly boundary."
)]
pub fn fill_spot_shadow_caster_plan(
    plan: &mut SpotShadowCasterPlan,
    occ: &SpotShadowSceneOccupancy,
    gfx: Option<&render_frontend::GfxScene>,
    world: &WorldScene,
    view: Option<&PreparedSceneView>,
    xmodel: Option<&XModelDrawPlan>,
    catalog: &super::RuntimeMaterialCatalog,
    retained: &StaticDrawLane,
    world_run_surfs: &[u16],
    world_ranges: &[(u32, u32)],
    world_vertex_count: u32,
    smodel_ranges: &[(u32, u32)],
    smodel: Option<&SmodelGpuPlan>,
    lod_ramp: LodRampArgs,
    scene_time: u32,
    sm_enable: Option<bool>,
    sm_sun_enable: Option<bool>,
    portal: Option<&render_gpu::contracts::PortalView>,
) {
    plan.clear_frame();
    let lights = spot_lights(world);
    if lights.is_empty() {
        return;
    }
    if !lighting_iw4::generate_runs_choose(sm_enable, None) {
        return;
    }
    let Some(view) = view.filter(|v| v.ready) else {
        return;
    };
    let draws = xmodel.map(|p| p.draws.as_slice()).unwrap_or(&[]);
    let mut used = used_from_shadow_geom_and_xmodel(world, draws);
    if lighting_iw4::generate_clears_used_bits_through_sun(
        sm_sun_enable.unwrap_or(lighting_iw4::SM_SUN_ENABLE_DEFAULT),
        world.sun_primary_light_count,
    ) {
        lighting_iw4::clear_used_bits_1_through_sun(&mut used, world.sun_primary_light_count);
    }
    let Some(choose) = spot_shadow_choose(
        &mut plan.history,
        used,
        lighting_iw4::SpotShadowScene {
            lights: &lights,
            sun_primary_index: world.sun_primary_light_count,
            shadowable_light_count: lights.len() as u32,
            primary_light_count: lights.len() as u32,
            dist_cull_regions: None,
        },
        lighting_iw4::SpotShadowView {
            origin: view.eye.to_array(),
            forward: view.forward.to_array(),
        },
        scene_time,
        lighting_iw4::SpotShadowSelectionPolicy {
            force: lighting_iw4::SpotShadowUsedForce::None,
            fast: false,
            dvars: host_dvars(world.sun_sample_size_near),
            luma: SPOT_SHADOW_SCORE_LUMA,
        },
    ) else {
        return;
    };
    let fe = spot_shadow_emit_frontend(&choose, &lights, lights.len() as u32, 0.0, false);
    // Selection updates history even when no light emits a shadow this frame.
    // Visibility and caster indices only have consumers in emitted slots.
    if fe
        .slots
        .iter()
        .take(SPOT_SHADOW_SM_LIGHT_CAP)
        .all(Option::is_none)
    {
        return;
    }
    let word_n = spot_shadow_primary_vis_word_count(
        1,
        lighting_iw4::SPOT_SHADOW_CFG_INDEX_ENTS,
        world.sun_primary_light_count,
        lights.len() as u32,
    );
    if word_n == 0 {
        return;
    }
    let mut vis = vec![0u32; word_n];
    if let Some(scene) = gfx {
        for dobj in &scene.scene_dobjs {
            let entnum = render_frontend::scene_info_entnum(dobj.info);
            spot_shadow_link_entity(
                &mut vis,
                0,
                entnum,
                dobj.origin,
                dobj.radius.unwrap_or(0.0),
                &world.primary_light_cull,
                world.sun_primary_light_count,
            );
        }
        for model in &scene.scene_models {
            let entnum = render_frontend::scene_info_entnum(model.info);
            spot_shadow_link_entity(
                &mut vis,
                0,
                entnum,
                model.origin,
                model.radius.unwrap_or(0.0),
                &world.primary_light_cull,
                world.sun_primary_light_count,
            );
        }
    }
    let mut brush_vis = vec![0u32; 512];
    for brush in &world.dyn_ent_brushes {
        spot_shadow_link_dyn_brush_vis(
            &mut brush_vis,
            u32::from(brush.index),
            brush.origin,
            0.0,
            &world.primary_light_cull,
            world.sun_primary_light_count,
        );
    }
    let mut dobj_in = vec![
        lighting_iw4::SpotShadowCasterIn {
            info: 0,
            vis_lit: false,
            bounds_ok: false,
            box_mid: [0.0; 3],
            box_half: [0.0; 3],
        };
        occ.dobjs.len()
    ];
    let mut model_in = vec![
        lighting_iw4::SpotShadowCasterIn {
            info: 0,
            vis_lit: false,
            bounds_ok: false,
            box_mid: [0.0; 3],
            box_half: [0.0; 3],
        };
        occ.models.len()
    ];
    let shadow_materials = xmodel.map_or_else(Vec::new, |plan| {
        super::retained_list::xmodel_shadow_materials(plan, catalog)
    });
    let identity = RetainedIdentityIndex::with_xmodels(retained, &shadow_materials);
    // A scene entity can own many surfaces. Resolve them once in draw order;
    // each shadow slot then visits only that entity's retained surfaces.
    let mut xmodel_by_entity = HashMap::<u32, Vec<RetainedDrawItem>>::default();
    if !identity.xmodel.is_empty() {
        for draw in draws {
            if let Some(entnum) = draw.scene_entnum
                && let Some(&item) = identity.xmodel(draw.surface, draw.object_id)
            {
                xmodel_by_entity.entry(entnum).or_default().push(item);
            }
        }
    }
    for slot in fe.slots.iter().take(SPOT_SHADOW_SM_LIGHT_CAP) {
        let Some(slot) = slot else {
            continue;
        };
        let Some(light) = lights.get(usize::from(slot.light_index)) else {
            continue;
        };
        let Ok(_) = spot_shadow_fill_occupancy(
            &occ.dobjs,
            Some(vis.as_slice()),
            0,
            u32::from(slot.light_index),
            world.sun_primary_light_count,
            lights.len() as u32,
            &mut dobj_in,
        ) else {
            continue;
        };
        let Ok(_) = spot_shadow_fill_occupancy(
            &occ.models,
            Some(vis.as_slice()),
            0,
            u32::from(slot.light_index),
            world.sun_primary_light_count,
            lights.len() as u32,
            &mut model_in,
        ) else {
            continue;
        };
        let mut mark = vec![0u8; SPOT_SHADOW_ENT_MARK_LEN];
        spot_shadow_walk_casters(
            slot.walks_casters,
            light,
            &dobj_in,
            &model_in,
            u32::MAX,
            &mut mark,
        );
        plan.marked_n = plan
            .marked_n
            .saturating_add(mark.iter().filter(|&&b| b != 0).count() as u32);
        let mut bsp_ids = [0u16; 512];
        let geom = world.shadow_geometry.get(usize::from(slot.light_index));
        let bsp_n = spot_shadow_tess_bsp_surfs(
            slot.walks_casters,
            geom.map(|g| g.surfaces.as_slice()).unwrap_or(&[]),
            &mut bsp_ids,
        );
        let mut items = retained_world_for_surfs(&bsp_ids[..bsp_n], &identity);
        let mut smodel_ids = [0u16; 512];
        let sm_n = spot_shadow_filter_smodel_ids(
            slot.walks_casters,
            geom.map(|g| g.smodels.as_slice()).unwrap_or(&[]),
            |id| {
                let inst = world
                    .static_model_instances
                    .get(usize::from(id))
                    .and_then(|inst| inst.as_ref())?;
                if !lighting_iw4::spot_shadow_smodel_casts(inst.flags) {
                    return None;
                }
                let eye = view.eye.to_array();
                let dx = inst.origin[0] - eye[0];
                let dy = inst.origin[1] - eye[1];
                let dz = inst.origin[2] - eye[2];
                let dist_sq = dx * dx + dy * dy + dz * dz;
                if smodel_cull_dist_hides(inst.cull_dist, dist_sq, lod_ramp.scale_last) {
                    return None;
                }
                let mesh = world.static_model_meshes.get(inst.mesh);
                smodel_camera_lod(
                    mesh.and_then(|m| m.lod),
                    inst.origin,
                    inst.scale,
                    Some(view.eye),
                    &lod_ramp,
                )?;
                Some(inst.flags)
            },
            &mut smodel_ids,
        );
        items.extend(retained_smodel_for_lod_in(
            &smodel_ids[..sm_n],
            &identity,
            smodel,
            view.eye,
            &lod_ramp,
            world
                .cull
                .as_ref()
                .map_or(&[][..], |cull| cull.smodel_vis.as_slice()),
            world.cull.as_ref().and_then(|cull| {
                cull.gpu_static_candidates.as_ref()?;
                Some((
                    cull.static_model_bounds.as_ref(),
                    view.frustum_planes.as_slice(),
                ))
            }),
        ));
        for brush in &world.dyn_ent_brushes {
            if brush.brush_model == 0 {
                continue;
            }
            let Some(bit) = spot_shadow_dyn_brush_vis_bit_index(
                u32::from(brush.index),
                u32::from(slot.light_index),
                world.sun_primary_light_count,
                lights.len() as u32,
            ) else {
                continue;
            };
            if !spot_shadow_dyn_brush_tess_admits(
                slot.walks_casters,
                spot_shadow_primary_vis_bit(&brush_vis, bit),
            ) {
                continue;
            }
            let Some(model) = world
                .cull
                .as_ref()
                .and_then(|cull| cull.brush_models.get(usize::from(brush.brush_model)))
            else {
                continue;
            };
            let start = u32::from(model.start_surf);
            let count = u32::from(model.surface_count);
            let ids: Vec<u16> = (start..start.saturating_add(count))
                .filter_map(|s| u16::try_from(s).ok())
                .collect();
            items.extend(retained_world_for_surfs(&ids, &identity));
        }
        let mut dobj_vis = [0u8; lighting_iw4::SPOT_SHADOW_SCENE_DOBJ_VIS_STRIDE
            * lighting_iw4::SPOT_SHADOW_SM_LIGHT_CAP];
        let cam = gfx
            .filter(|s| s.scene_ent_walked)
            .map(|s| s.scene_ent_visible.as_slice());
        let entnums: Vec<u32> = gfx
            .map(|s| {
                s.scene_dobjs
                    .iter()
                    .map(|d| render_frontend::scene_info_entnum(d.info))
                    .collect()
            })
            .unwrap_or(Vec::new());
        let pose_ok: Vec<bool> = gfx
            .map(|s| {
                s.scene_dobjs
                    .iter()
                    .map(|d| lighting_iw4::spot_shadow_175d0_pose_ok(d.cull_gate))
                    .collect()
            })
            .unwrap_or(Vec::new());
        spot_shadow_fill_scene_dobj_vis(
            &mut dobj_vis,
            slot.slot_index,
            &entnums,
            cam,
            Some(pose_ok.as_slice()),
        );
        if let (Some(scene), Some(_)) = (gfx, xmodel) {
            let mut idxs = [0u32; 512];
            let vis_n = spot_shadow_tess_scene_dobj_indices(
                &dobj_vis,
                slot.slot_index,
                scene.scene_dobjs.len() as u32,
                &mut idxs,
            );
            for &si in &idxs[..vis_n] {
                let Some(dobj) = scene.scene_dobjs.get(si as usize) else {
                    continue;
                };
                let entnum = render_frontend::scene_info_entnum(dobj.info);
                if entnum < SPOT_SHADOW_ENT_MARK_LEN as u32
                    && let Some(draws) = xmodel_by_entity.get(&entnum)
                {
                    items.extend_from_slice(draws);
                }
            }
            let mut model_vis = [0u8; lighting_iw4::SPOT_SHADOW_SCENE_MODEL_VIS_STRIDE
                * lighting_iw4::SPOT_SHADOW_SM_LIGHT_CAP];
            let model_entnums: Vec<u32> = scene
                .scene_models
                .iter()
                .map(|m| render_frontend::scene_info_entnum(m.info))
                .collect();
            spot_shadow_fill_scene_model_vis(
                &mut model_vis,
                slot.slot_index,
                &model_entnums,
                cam,
                None,
            );
            let vis_n = spot_shadow_tess_scene_model_indices(
                &model_vis,
                slot.slot_index,
                scene.scene_models.len() as u32,
                &mut idxs,
            );
            for &si in &idxs[..vis_n] {
                let Some(model) = scene.scene_models.get(si as usize) else {
                    continue;
                };
                let entnum = render_frontend::scene_info_entnum(model.info);
                if entnum < SPOT_SHADOW_ENT_MARK_LEN as u32
                    && let Some(draws) = xmodel_by_entity.get(&entnum)
                {
                    items.extend_from_slice(draws);
                }
            }
        }
        if let Some(xmodel) = xmodel {
            items.extend(retained_xmodel_for_marked_in(
                &mark,
                &xmodel.draws,
                &identity,
            ));
        }
        let mut model_surfaces = HashSet::default();
        items.retain(|item| match item.kind {
            RetainedDrawKind::XModel {
                surface, object_id, ..
            } => model_surfaces.insert((surface, object_id)),
            _ => true,
        });
        if let Some(portal) = portal {
            append_portal_spot_casters(&mut items, &shadow_materials, draws, portal, light);
        }
        let xmodel_ranges = xmodel.map(|p| p.range_rows()).unwrap_or(&[]);
        let packed = build_shadow_geometry(
            &items,
            world_run_surfs,
            world_ranges,
            world_vertex_count,
            smodel_ranges,
            xmodel_ranges,
        );
        if !packed.is_empty() {
            let start = plan.items.len();
            plan.items.extend(items);
            plan.input_ranges.push(start..plan.items.len());
            plan.emitted.push(*slot);
            plan.packed.push(packed);
        }
    }
}

// Native scene visibility belongs to the owner pose. A destination clone must
// be tested against the destination light even when that owner was not marked.
fn append_portal_spot_casters(
    items: &mut Vec<RetainedDrawItem>,
    materials: &[RetainedDrawItem],
    draws: &[XModelSurfaceDraw],
    portal: &render_gpu::contracts::PortalView,
    light: &SpotShadowableLight,
) {
    let bounds: HashMap<_, _> = draws
        .iter()
        .map(|draw| ((draw.surface, draw.object_id), draw.caster_bound))
        .collect();
    for item in materials {
        let RetainedDrawKind::XModel {
            surface,
            object_id,
            world_from_local,
            ..
        } = item.kind
        else {
            continue;
        };
        let instances = portal.entity_instances(&item.kind);
        if instances.len() < 2 {
            continue;
        }
        items.retain(|row| {
            !matches!(row.kind, RetainedDrawKind::XModel {
            surface: s, object_id: o, .. } if s == surface && o == object_id)
        });
        for placement in instances {
            let bound = super::retained_list::portal_caster_bound(
                bounds.get(&(surface, object_id)).copied().flatten(),
                world_from_local,
                placement.world_from_local,
            );
            if !portal_spot_caster_kept(portal, placement.world_from_local, bound, light) {
                continue;
            }
            let mut copy = *item;
            placement.apply_to(&mut copy.kind);
            items.push(copy);
        }
    }
}

fn portal_spot_caster_kept(
    portal: &render_gpu::contracts::PortalView,
    pose: Mat4,
    bound: Option<crate::scene::XModelCasterBound>,
    light: &SpotShadowableLight,
) -> bool {
    if portal.point_tag(pose.w_axis.truncate().to_array()) != portal.point_tag(light.origin) {
        return false;
    }
    // Conservative sphere rejection; the light projection clips the cone.
    bound.is_none_or(|bound| {
        Vec3::from_array(bound.origin).distance_squared(Vec3::from_array(light.origin))
            <= (light.radius + bound.radius).powi(2)
    })
}
