mod common;
mod fx_lane;
mod smodel;
mod static_lane;
mod xmodel_lane;
use common::{merge_presorted_retained, with_catalog};
pub(crate) use common::{mix_draw_membership, retained_draw_order_tie};
pub use fx_lane::FxDrawLane;
pub(crate) use fx_lane::rebuild_fx_draw_lane_into;
use smodel::{
    SmodelBucketEmitSource, SmodelDestinationPass,
    SmodelDestinationWriter, smodel_lod_path,
};
pub(crate) use static_lane::rebuild_static_draw_lane_into;
pub use static_lane::StaticDrawLane;
pub use xmodel_lane::XModelDrawLane;
pub(crate) use xmodel_lane::rebuild_xmodel_draw_lane_into;

use super::tess::smodel::{LodRampArgs, SmodelGpuPlan, smodel_camera_lod};
use super::tess::xmodel::{XMODEL_OBJECT_ID_VIEWMODEL, XModelDrawPlan};
use crate::prepare::scene::smodel_lighting::WorldSmodelLighting;
use common::world_surface_rank;
use dpvs_iw4::{GfxDrawSurf, pack_xmodel_rigid_skinned_draw_surf};
use glam::prelude::*;

pub use render_gpu::contracts::{BspCameraLane, RetainedDrawItem, RetainedDrawKind};

#[derive(Clone, Debug, Default)]
pub struct SunShadowCasterPlan {
    pub generation_id: super::MaterialGenerationId,
    pub items: Vec<RetainedDrawItem>,

    pub bsp_ids: Vec<u16>,
    pub bsp_ids_far: Vec<u16>,

    pub root_items: Option<std::sync::Arc<Vec<RetainedDrawItem>>>,
    pub sun_lod: Option<render_gpu::contracts::ModelLodFrame>,

    pub sun_near_n: usize,

}

#[must_use]
pub(crate) fn bmodel_owner_for_surf(
    surf: u16,
    models: &[asset_world::GfxBrushModelSurfs],
    poses: &[Mat4],
) -> Option<(u16, Mat4)> {
    let s = usize::from(surf);
    for (index, model) in models.iter().enumerate().skip(1) {
        let start = usize::from(model.start_surf);
        let end = start.saturating_add(usize::from(model.surface_count));
        if s >= start && s < end {
            return Some((
                u16::try_from(index).ok()?,
                poses.get(index).copied().unwrap_or(Mat4::IDENTITY),
            ));
        }
    }
    None
}

pub(crate) fn extra_bmodel_surfs_with_pose<'a>(
    models: &'a [asset_world::GfxBrushModelSurfs],
    already_bit0: &'a asset_world::SurfaceCastsSunShadow,
    world_from_local: &'a [Mat4],
) -> impl Iterator<Item = (usize, Mat4)> + 'a {
    models
        .iter()
        .enumerate()
        .skip(1)
        .flat_map(move |(index, model)| {
            let pose = world_from_local
                .get(index)
                .copied()
                .unwrap_or(Mat4::IDENTITY);
            let start = usize::from(model.start_surf);
            let last = start
                .saturating_add(usize::from(model.surface_count))
                .min(already_bit0.len());
            (start..last)
                .filter(move |&surf| !already_bit0.get(surf))
                .map(move |surf| (surf, pose))
        })
}

fn emit_world_sun_shadow_surf(
    surf: usize,
    cull: &crate::prepare::scene::world::WorldCull,
    world_plan: &super::WorldDrawGpuPlan,
    catalog: &super::RuntimeMaterialCatalog,
    plan: &mut SunShadowCasterPlan,
    world_from_local: Mat4,
) {
    let Some(surf_u16) = u16::try_from(surf).ok() else {
        return;
    };
    let packed = if let Some(word) = cull
        .capture
        .packed_draw_surfs
        .get(surf)
        .copied()
        .filter(|word| word.packed != 0)
    {
        word.packed
    } else {
        let Some(material_id) = cull.surface_materials.get(surf).copied().flatten() else {
            return;
        };
        let Some(packed) = catalog
            .derived(material_id)
            .and_then(|material| material.baked_draw_surf)
        else {
            return;
        };
        let scene_light = cull.surface_primary_lights.get(surf).copied().unwrap_or(0);
        super::with_scene_light_index(packed, scene_light)
    };
    let samplers = world_plan
        .surface_sampler_inputs
        .get(surf)
        .copied()
        .unwrap_or_else(render_gpu::contracts::SurfaceSamplerInputs::default);

    let world_rank = world_surface_rank(Some(cull), surf, packed, catalog);
    plan.items.push(with_catalog(
        packed,
        world_rank,
        RetainedDrawKind::world_with_pose(surf_u16, world_from_local),
        samplers,
        catalog,
    ));
}

pub(crate) fn sun_shadow_bsp_range(
    dpvs: &crate::prepare::scene::world::WorldDpvs,
    surf_count: usize,
) -> (u32, u32) {
    let begin = dpvs.lit_opaque_begin;
    let end = if dpvs.emissive_surfs_end > begin {
        dpvs.emissive_surfs_end
    } else if dpvs.lit_opaque_end > begin {
        dpvs.lit_opaque_end
    } else {
        surf_count as u32
    };
    let end = dpvs
        .camera_ranges
        .iter()
        .filter(|r| r.kind == asset_world::CameraRangeKind::LitOpaque)
        .map(|r| r.end)
        .fold(end, u32::max);
    (begin, end.min(surf_count as u32))
}

fn emit_bsp_sun_shadow_from_vis(
    vis: &[u8],
    cull: &crate::prepare::scene::world::WorldCull,
    world_plan: &super::WorldDrawGpuPlan,
    catalog: &super::RuntimeMaterialCatalog,
    plan: &mut SunShadowCasterPlan,
    bsp_ids: &mut Vec<u16>,
) {
    let n = cull.surface_materials.len();
    let (begin, end) = if cull.cell_vis_world == 0 {
        sun_shadow_bsp_range(&cull.dpvs, n)
    } else {
        let Some(layer) = cull
            .atlas_layers
            .iter()
            .find(|layer| layer.world == cull.cell_vis_world)
        else {
            return;
        };
        let (begin, end) = sun_shadow_bsp_range(&layer.dpvs, layer.surface_count);
        (
            begin + layer.surface_base as u32,
            end + layer.surface_base as u32,
        )
    };
    if !cull.capture.packed_draw_surfs.is_empty() {
        let cap = end.saturating_sub(begin) as usize;
        if bsp_ids.len() < cap {
            bsp_ids.resize(cap, 0);
        }
        let got = render_frontend::add_bsp_sun_shadow_partition(
            begin,
            end,
            vis,
            cull.capture.casters.words(),
            &cull.capture.packed_draw_surfs,
            &mut bsp_ids[..cap],
        );
        for &surf in &bsp_ids[..got] {
            emit_world_sun_shadow_surf(
                usize::from(surf),
                cull,
                world_plan,
                catalog,
                plan,
                Mat4::IDENTITY,
            );
        }
    } else {
        let last = (end as usize).min(n);
        for surf in begin as usize..last {
            if vis.get(surf).copied().unwrap_or(0) == 0 {
                continue;
            }
            if !cull.capture.casters.get(surf) {
                continue;
            }
            emit_world_sun_shadow_surf(surf, cull, world_plan, catalog, plan, Mat4::IDENTITY);
        }
    }
}

fn emit_extra_bmodel_sun_shadow_from_vis(
    vis: &[u8],
    cull: &crate::prepare::scene::world::WorldCull,
    world_plan: &super::WorldDrawGpuPlan,
    catalog: &super::RuntimeMaterialCatalog,
    plan: &mut SunShadowCasterPlan,
) {
    for (surf, pose) in extra_bmodel_surfs_with_pose(
        &cull.brush_models,
        &cull.capture.casters,
        &cull.bmodel_world_from_local,
    ) {
        if vis.get(surf).copied().unwrap_or(0) == 0 {
            continue;
        }
        emit_world_sun_shadow_surf(surf, cull, world_plan, catalog, plan, pose);
    }
}

/// The world rows of a caster-cell set are immutable across the two sun
/// cascades. The GPU tests each resident surface against the current cascade
/// clip planes; moving brush submodels keep their exact CPU admission.
pub(crate) fn bake_resident_sun_bsp(
    vis: &[u8],
    cull: &crate::prepare::scene::world::WorldCull,
    world_plan: &super::WorldDrawGpuPlan,
    catalog: &super::RuntimeMaterialCatalog,
    bsp_ids: &mut Vec<u16>,
) -> SunShadowCasterPlan {
    let mut plan = SunShadowCasterPlan { generation_id: catalog.generation_id(), ..Default::default() };
    emit_bsp_sun_shadow_from_vis(vis, cull, world_plan, catalog, &mut plan, bsp_ids);
    sort_sun_rows(&mut plan.items);
    plan
}

fn sort_sun_rows(items: &mut [RetainedDrawItem]) {
    items.sort_unstable_by_key(|item| (item.host_sort_key(), retained_draw_order_tie(&item.kind)));
}

/// Every placement/LOD has one retained set of shadow material commands. The
/// LOD and distance gate still answer the current camera, but no material
/// lookup, surface expansion or custom-surface bookkeeping runs per cascade.
pub(crate) struct ResidentSunSmodels {
    lods: Vec<[Vec<RetainedDrawItem>; 4]>,
}

impl ResidentSunSmodels {
    pub(crate) fn new(
        plan: &SmodelGpuPlan,
        catalog: &super::RuntimeMaterialCatalog,
        lighting: Option<&WorldSmodelLighting>,
    ) -> Self {
        let mut destinations = Vec::new();
        let lods = plan.placements.iter().enumerate().map(|(i, placement)| {
            std::array::from_fn(|lod| {
                let Some(mesh) = plan.meshes.get(placement.mesh) else { return Vec::new() };
                if mesh.surfaces_by_lod[lod].is_empty() {
                    return Vec::new();
                }
                if !super::smodel_casts_sun_shadow(placement.flags)
                    || u16::try_from(placement.lighting_slot.unwrap_or(i)).is_err()
                {
                    return Vec::new();
                }
                let packed_lighting = placement.packed_lighting.or_else(|| {
                    placement.lighting_slot.and_then(|slot| lighting.and_then(|l| l.packed_lighting_for_slot(slot)))
                });
                let source = SmodelBucketEmitSource {
                    placement: i as u32,
                    lod: lod as u8,
                    world_from_local: placement.world_from_local,
                    lighting_handle: 0,
                    packed_lighting,
                    pass: SmodelDestinationPass::SunShadow,
                };
                destinations.clear();
                SmodelDestinationWriter {
                    smodel_plan: plan, catalog, out: &mut destinations,
                }.expand(source, smodel_lod_path(mesh, lod));
                destinations.iter().copied().map(|r| r.into_item(catalog)).collect()
            })
        }).collect();
        Self { lods }
    }

    fn selected(
        &self,
        smodel_plan: &SmodelGpuPlan,
        authored_slot: usize,
        eye: Option<Vec3>,
        ramp: &LodRampArgs,
    ) -> Option<&[RetainedDrawItem]> {
        let i = smodel_plan.authored_placement_indices.get(authored_slot).copied().flatten()?;
        let placement = smodel_plan.placements.get(i)?;
        let mesh = smodel_plan.meshes.get(placement.mesh)?;
        let lod = smodel_camera_lod(mesh.lod, placement.origin, placement.scale, eye, ramp)?;
        Some(self.lods.get(i)?.get(usize::from(lod))?.as_slice())
    }
}

/// All rigid LOD rows in the authored caster-cell domain. The GPU chooses
/// the current LOD and distance visibility; only unique-skinned owners need
/// CPU selection because their geometry still uses a direct stream.
#[derive(Default)]
pub(crate) struct RootSunSelection {
    valid: bool,
    skinned_slots: Vec<usize>,
    items: std::sync::Arc<Vec<RetainedDrawItem>>,
}

fn skinned_sun_rows(rows: &[RetainedDrawItem]) -> bool {
    rows.first().is_some_and(|row| matches!(row.kind, RetainedDrawKind::Smodel {
        stream: Some(lighting_iw4::SmodelSurfPath::Skinned), ..
    }))
}

impl RootSunSelection {
    pub(crate) fn invalidate(&mut self) { self.valid = false; }

    fn refresh(&mut self, models: &ResidentSunSmodels, plan: &SmodelGpuPlan, vis: &[u8], bsp: &[RetainedDrawItem]) {
        if self.valid { return; }
        self.skinned_slots.clear();
        let mut items = Vec::new();
        for (slot, _) in dpvs_iw4::sun_shadow_smodel_slots([vis, vis], &plan.shadow_draw_insts, None, None) {
            let Some(placement) = plan.authored_placement_indices.get(slot).copied().flatten() else { continue; };
            let Some(lods) = models.lods.get(placement) else { continue; };
            let mut has_skinned = false;
            for rows in lods {
                if skinned_sun_rows(rows) {
                    has_skinned = true;
                } else {
                    items.extend_from_slice(rows);
                }
            }
            if has_skinned { self.skinned_slots.push(slot); }
        }
        sort_sun_rows(&mut items);
        self.items = std::sync::Arc::new(merge_presorted_retained(bsp, &items));
        self.valid = true;
    }
}

pub(crate) struct SunShadowBake<'a> {
    pub(crate) cull: &'a crate::prepare::scene::world::WorldCull,
    pub(crate) world_plan: &'a super::WorldDrawGpuPlan,
    pub(crate) smodel_plan: &'a SmodelGpuPlan,
    pub(crate) catalog: &'a super::RuntimeMaterialCatalog,
    pub(crate) smodel_rows: &'a ResidentSunSmodels,
}

impl SunShadowBake<'_> {
    pub(crate) fn bake_bsp(
        &self,
        world_vis: &[u8],
        resident_bsp: Option<&SunShadowCasterPlan>,
        bsp_ids: &mut Vec<u16>,
    ) -> SunShadowCasterPlan {
        let mut plan = SunShadowCasterPlan {
            generation_id: self.catalog.generation_id(), ..Default::default()
        };
        if resident_bsp.is_none() {
            emit_bsp_sun_shadow_from_vis(world_vis, self.cull, self.world_plan, self.catalog, &mut plan, bsp_ids);
        }
        if !world_vis.is_empty() {
            emit_extra_bmodel_sun_shadow_from_vis(world_vis, self.cull, self.world_plan, self.catalog, &mut plan);
        }

        plan
    }

    pub(crate) fn finish(
        &self,
        plans: &mut [SunShadowCasterPlan; 2],
        vis: [&[u8]; 2],
        direct_model_planes: Option<[&[[f32; 4]]; 2]>,
        root: Option<&mut RootSunSelection>,
        resident_bsp: Option<&SunShadowCasterPlan>,
        eye: Option<Vec3>,
        ramp: &LodRampArgs,
    ) -> Option<std::sync::Arc<Vec<RetainedDrawItem>>> {
        let resident_items = resident_bsp.map(|bsp| bsp.items.as_slice());
        let mut shared = None;
        let resident_items = if let Some(root) = root {
            root.refresh(self.smodel_rows, self.smodel_plan, vis[0], resident_items.unwrap_or_default());
            let planes = direct_model_planes.expect("root model planes");
            for &slot in &root.skinned_slots {
                let Some(inst) = self.smodel_plan.shadow_draw_insts.get(slot) else { continue; };
                if !dpvs_iw4::sun_shadow_smodel_admits(inst, eye.map(|v| v.to_array()), ramp.scale_last) { continue; }
                let Some(rows) = self.smodel_rows.selected(self.smodel_plan, slot, eye, ramp) else { continue; };
                if !skinned_sun_rows(rows) { continue; }
                let Some(&bounds) = self.cull.dpvs.smodel_bounds.get(slot) else { continue; };
                for (plan, planes) in plans.iter_mut().zip(planes) {
                    if !dpvs_iw4::bounds_culled(bounds, planes) {
                        plan.items.extend_from_slice(rows);
                    }
                }
            }
            if plans.iter().all(|plan| plan.items.iter().all(|item| !matches!(item.kind, RetainedDrawKind::World { .. }))) {
                shared = Some(std::sync::Arc::clone(&root.items));
                None
            } else {
                Some(root.items.as_slice())
            }
        } else {
            for (slot, visible) in dpvs_iw4::sun_shadow_smodel_slots(
                vis, &self.smodel_plan.shadow_draw_insts,
                eye.map(|eye| eye.to_array()), ramp.scale_last,
            ) {
                if let Some(rows) = self.smodel_rows.selected(self.smodel_plan, slot, eye, ramp) {
                    for (plan, visible) in plans.iter_mut().zip(visible) {
                        if visible { plan.items.extend_from_slice(rows); }
                    }
                }
            }
            resident_items
        };
        let finish = |plan: &mut SunShadowCasterPlan| {
            sort_sun_rows(&mut plan.items);
            if let Some(resident) = resident_items {
                plan.items = merge_presorted_retained(resident, &plan.items);
            }
        };
        let [near, far] = plans;
        rayon::join(|| finish(near), || finish(far));
        shared
    }
}

pub(crate) fn fill_smodel_draw_inst_shadow(
    out: &mut Vec<dpvs_iw4::GfxStaticModelDrawInstShadow>,
    cull_dists: &[u16],
    smodel_plan: &SmodelGpuPlan,
) {
    let n = smodel_plan.authored_placement_indices.len();
    if out.len() != n {
        out.clear();
        out.resize(
            n,
            dpvs_iw4::GfxStaticModelDrawInstShadow {
                flags: 0,
                cull_dist: 0,
                origin: [0.0; 3],
            },
        );
    }
    out.fill(dpvs_iw4::GfxStaticModelDrawInstShadow {
        flags: 0,
        cull_dist: 0,
        origin: [0.0; 3],
    });
    for (authored_slot, placement_i) in smodel_plan.authored_placement_indices.iter().enumerate() {
        let Some(placement) = placement_i.and_then(|i| smodel_plan.placements.get(i)) else {
            continue;
        };
        out[authored_slot] = dpvs_iw4::GfxStaticModelDrawInstShadow {
            flags: placement.flags,
            cull_dist: cull_dists.get(authored_slot).copied().unwrap_or(0),
            origin: placement.world_from_local.w_axis.truncate().to_array(),
        };
    }
}

/// One dynamic caster and the sphere the partition test reads. A caster with no
/// sphere is admitted to both partitions, which is what the collector did for
/// every caster before the bound existed.
struct DynamicSunCaster {
    item: RetainedDrawItem,
    bound: Option<crate::scene::XModelCasterBound>,
}

/// The dynamic casters a partition keeps, in the order `merge_presorted_retained`
/// needs. Filtering a sorted slice preserves the order, so the sort happens once
/// for both partitions.
fn partition_dynamic_casters(
    dynamic: &[DynamicSunCaster],
    planes: &[[f32; 4]],
) -> Vec<RetainedDrawItem> {
    dynamic
        .iter()
        .filter(|caster| dynamic_caster_kept(caster.bound, planes))
        .map(|caster| caster.item)
        .collect()
}

/// A caster is kept unless its own sphere is wholly outside the partition.
/// No planes and no bound both mean "kept": the partition that states nothing
/// and the producer that states nothing each widen the volume rather than
/// dropping a shadow.
fn dynamic_caster_kept(
    bound: Option<crate::scene::XModelCasterBound>,
    planes: &[[f32; 4]],
) -> bool {
    if planes.is_empty() {
        return true;
    }
    bound.is_none_or(|bound| !bound.outside(planes))
}

pub(crate) fn merge_sun_shadow_caster_partitions(
    near: &mut SunShadowCasterPlan,
    far: &mut SunShadowCasterPlan,
    xmodel: Option<&XModelDrawPlan>,
    catalog: &super::RuntimeMaterialCatalog,
    partition_planes: [&[[f32; 4]]; 2],
    portal: Option<&render_gpu::contracts::PortalView>,
) -> (Vec<RetainedDrawItem>, Vec<RetainedDrawItem>) {
    let mut dynamic = match xmodel {
        Some(xmodel) => collect_xmodel_sun_shadow_casters(xmodel, catalog, portal),
        None => Vec::new(),
    };
    if dynamic.is_empty() {
        return (
            std::mem::take(&mut near.items),
            std::mem::take(&mut far.items),
        );
    }
    dynamic.sort_unstable_by_key(|caster| {
        (
            caster.item.host_sort_key(),
            retained_draw_order_tie(&caster.item.kind),
        )
    });
    let near_dynamic = partition_dynamic_casters(&dynamic, partition_planes[0]);
    let far_dynamic = partition_dynamic_casters(&dynamic, partition_planes[1]);
    (
        merge_presorted_retained(&near.items, &near_dynamic),
        merge_presorted_retained(&far.items, &far_dynamic),
    )
}

fn collect_xmodel_sun_shadow_casters(
    xmodel: &XModelDrawPlan,
    catalog: &super::RuntimeMaterialCatalog,
    portal: Option<&render_gpu::contracts::PortalView>,
) -> Vec<DynamicSunCaster> {
    let mut items = Vec::new();
    for draw in &xmodel.draws {
        if draw.object_id == XMODEL_OBJECT_ID_VIEWMODEL || draw.is_scope {
            continue;
        }

        let Some(item) = xmodel_shadow_draw(xmodel, draw, catalog) else {
            continue;
        };
        if !super::material_runtime::add_surf_has_technique(
            catalog,
            asset_material::runtime::MaterialDrawKey::new(item.key, item.material_rank),
            super::TechType(super::SUN_SHADOW_CASTER_TECH),
        ) {
            continue;
        }
        if let Some(portal) = portal {
            for placement in portal.entity_instances(&item.kind) {
                let mut copy = item;
                placement.apply_to(&mut copy.kind);
                if !portal.camera_sun_caster(&copy.kind) {
                    continue;
                }
                let bound = portal_caster_bound(
                    draw.caster_bound,
                    draw.world_from_local,
                    placement.world_from_local,
                );
                items.push(DynamicSunCaster { item: copy, bound });
            }
        } else {
            items.push(DynamicSunCaster {
                item,
                bound: draw.caster_bound,
            });
        }
    }
    items
}

pub(super) fn xmodel_shadow_materials(
    xmodel: &XModelDrawPlan,
    catalog: &super::RuntimeMaterialCatalog,
) -> Vec<RetainedDrawItem> {
    xmodel
        .draws
        .iter()
        .filter(|draw| draw.object_id != XMODEL_OBJECT_ID_VIEWMODEL && !draw.is_scope)
        .filter_map(|draw| xmodel_shadow_draw(xmodel, draw, catalog))
        .collect()
}

fn xmodel_shadow_draw(
    xmodel: &XModelDrawPlan,
    draw: &super::tess::xmodel::XModelSurfaceDraw,
    catalog: &super::RuntimeMaterialCatalog,
) -> Option<RetainedDrawItem> {
    let material = xmodel.materials.get(draw.material as usize)?;
    let ordinal = material.material_sorted_index?;
    let baked = catalog
        .material_for_sorted_ordinal(ordinal)?
        .baked_draw_surf?;
    let key =
        pack_xmodel_rigid_skinned_draw_surf(GfxDrawSurf::from_packed(baked), draw.object_id).packed;
    Some(with_catalog(
        key,
        ordinal,
        RetainedDrawKind::XModel {
            portal_slice: None,
            portal_aperture: None,
            surface: draw.surface,
            material: draw.material,
            object_id: draw.object_id,
            world_from_local: draw.world_from_local,
            lighting_handle: draw.lighting_handle,
            packed_lighting: draw.packed_lighting,
            is_scope: draw.is_scope,
            scene_entnum: draw.scene_entnum,
        },
        super::SurfaceSamplerInputs {
            reflection_probe: Some(super::SurfaceReflectionProbeId(draw.reflection_probe_index)),
            ..Default::default()
        },
        catalog,
    ))
}

// The partition planes are in atlas space. Test the carried sphere, never the
// source-world sphere, before admitting a cloned caster to a cascade.
pub(super) fn portal_caster_bound(
    bound: Option<crate::scene::XModelCasterBound>,
    source: Mat4,
    destination: Mat4,
) -> Option<crate::scene::XModelCasterBound> {
    let carry = destination.as_dmat4() * source.as_dmat4().inverse();
    bound.map(|b| crate::scene::XModelCasterBound {
        origin: carry
            .transform_point3(glam::DVec3::from_array(b.origin.map(f64::from)))
            .as_vec3()
            .to_array(),
        radius: b.radius,
    })
}
