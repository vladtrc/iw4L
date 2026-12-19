use super::bmodel_owner_for_surf;
use super::common::{retained_draw_order_tie, with_catalog, world_surface_rank};
use super::smodel::{
    SmodelBucketEmitSource, SmodelDestinationPass, SmodelDestinationWriter, smodel_lod_path,
    smodel_vis_skips_slot,
};
use crate::assemble::drawsurf::tess::smodel::{
    LodRampArgs, SmodelGpuPlan, SmodelPlacement, smodel_camera_lod,
};
use crate::prepare::scene::cull::{WorldEyes, smodel_cull_dist_skips_slot};
use crate::prepare::scene::smodel_lighting::WorldSmodelLighting;
use crate::prepare::scene::world::WorldDrawItem;
use crate::prepare::scene::world::WorldScene;
use frame::collections::HashMap;
use render_gpu::contracts::{BspCameraLane, RetainedDrawItem, RetainedDrawKind};

const fn bsp_lane(kind: asset_world::CameraRangeKind) -> BspCameraLane {
    match kind {
        asset_world::CameraRangeKind::LitOpaque => BspCameraLane::LitOpaque,
        asset_world::CameraRangeKind::LitTrans => BspCameraLane::LitTrans,
        asset_world::CameraRangeKind::Decal => BspCameraLane::Decal,
        asset_world::CameraRangeKind::Emissive => BspCameraLane::Emissive,
    }
}

#[derive(Clone, Debug, Default)]
pub struct StaticDrawLane {
    pub(crate) generation_id: crate::assemble::drawsurf::MaterialGenerationId,

    // Compact pass projections share the one sorted retained row table.
    // A descriptor is never copied just to select another camera pass.
    colour: Vec<u32>,
    emissive: Vec<u32>,
    distortion: Vec<u32>,

    last_static: Option<(u64, u64, crate::scene::LodViewKey)>,

    ordered: Vec<u32>,
    world_owner: HashMap<u16, u32>,
    smodel_owner: HashMap<(u32, u8, u32), u32>,

    world_items: Vec<RetainedDrawItem>,

    smodel_items: Vec<RetainedDrawItem>,

    last_smodel_picks: Vec<SmodelLodPick>,
    root_rigid_items: Vec<RetainedDrawItem>,
    root_skinned: Vec<usize>,
    root_revision: Option<u64>,
    smodel_pick_scratch: Vec<SmodelLodPick>,

    pub(crate) world_run_surfs: Vec<u16>,

    pub(crate) membership_revision: u64,
}

impl StaticDrawLane {
    fn row(&self, index: u32) -> &RetainedDrawItem {
        static_row(&self.world_items, &self.smodel_items, index)
    }

    pub(crate) fn world_owner(&self, surf: u16) -> Option<&RetainedDrawItem> {
        self.world_owner.get(&surf).map(|&i| self.row(i))
    }

    pub(crate) fn smodel_owner(
        &self,
        placement: u32,
        lod: u8,
        surface: u32,
    ) -> Option<RetainedDrawItem> {
        let mut item = *self.row(*self.smodel_owner.get(&(placement, lod, surface))?);
        if let RetainedDrawKind::Smodel {
            surface: s,
            lod: l,
            lod_surfaces,
            ..
        } = &mut item.kind
        {
            *s = surface;
            *l = lod;
            *lod_surfaces = None;
        }
        Some(item)
    }

    pub(crate) fn camera_rows(
        &self,
        kind: crate::assemble::drawsurf::FrameProductKind,
    ) -> impl ExactSizeIterator<Item = &RetainedDrawItem> {
        use crate::assemble::drawsurf::FrameProductKind;
        let indices = match kind {
            FrameProductKind::Colour => &self.colour,
            FrameProductKind::Emissive => &self.emissive,
            FrameProductKind::Distortion => &self.distortion,
            _ => unreachable!("not a static camera pass"),
        };
        indices.iter().map(|&index| self.row(index))
    }
}

fn static_list_reusable(
    last: Option<&(u64, u64, crate::scene::LodViewKey)>,
    world_id: u64,
    vis_id: u64,
    eye_key: &crate::scene::LodViewKey,
    generation_hold: bool,
    has_static: bool,
) -> bool {
    generation_hold
        && has_static
        && last
            .is_some_and(|(world, vis, eye)| *world == world_id && *vis == vis_id && eye == eye_key)
}

fn world_static_reusable(last_world_id: Option<u64>, world_id: u64, generation_hold: bool) -> bool {
    generation_hold && last_world_id == Some(world_id)
}

fn smodel_descriptors_reusable(last: Option<&[SmodelLodPick]>, next: &[SmodelLodPick]) -> bool {
    last.is_some_and(|last| last == next)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SmodelLodPick {
    placement: u32,
    mesh: u32,
    lod: u8,
    lighting_handle: u32,
    packed_lighting: Option<[u8; 4]>,
}

fn collect_smodel_lod_picks(
    plan: Option<&SmodelGpuPlan>,
    smodel_vis: &[u8],
    cull_dists: &[u16],
    eyes: &WorldEyes,
    lod_args: &LodRampArgs,
    lighting: Option<&WorldSmodelLighting>,
    mut picks: Vec<SmodelLodPick>,
    direct_only: Option<&[usize]>,
    authored: Option<(&[dpvs_iw4::Bounds], &[[f32; 4]])>,
) -> Vec<SmodelLodPick> {
    picks.clear();
    let Some(plan) = plan else {
        return picks;
    };
    let placements: Box<dyn Iterator<Item = usize>> = match direct_only {
        Some(indices) => Box::new(indices.iter().copied()),
        None => Box::new(0..plan.placements.len()),
    };
    for placement_i in placements {
        let placement = &plan.placements[placement_i];
        let vis_slot = placement.lighting_slot.unwrap_or(placement_i);
        if smodel_vis_skips_slot(smodel_vis, vis_slot) {
            continue;
        }
        if let Some((bounds, planes)) = authored
            && bounds
                .get(vis_slot)
                .is_some_and(|&b| dpvs_iw4::bounds_culled(b, planes))
        {
            continue;
        }
        if smodel_cull_dist_skips_slot(
            cull_dists,
            vis_slot,
            placement.origin,
            eyes.at(placement.origin),
            lod_args.scale_last,
        ) {
            continue;
        }
        let Some(mesh) = plan.meshes.get(placement.mesh) else {
            continue;
        };
        let Some(lod) = smodel_camera_lod(
            mesh.lod,
            placement.origin,
            placement.scale,
            eyes.at(placement.origin),
            lod_args,
        ) else {
            continue;
        };
        if direct_only.is_some()
            && smodel_lod_path(mesh, usize::from(lod)) == Some(lighting_iw4::SmodelSurfPath::Rigid)
        {
            continue;
        }
        if let Some(pick) = smodel_descriptor_pick(placement_i, placement, plan, lighting, lod) {
            picks.push(pick);
        }
    }
    picks
}

fn refresh_root_picks(
    list: &mut StaticDrawLane,
    plan: Option<&SmodelGpuPlan>,
    vis: &[u8],
    lighting: Option<&WorldSmodelLighting>,
    revision: u64,
    generation_hold: bool,
    catalog: &crate::assemble::drawsurf::material_runtime::RuntimeMaterialCatalog,
) -> bool {
    if generation_hold && list.root_revision == Some(revision) {
        return false;
    }
    list.root_revision = Some(revision);
    list.root_rigid_items.clear();
    list.root_skinned.clear();
    if let Some(plan) = plan {
        let mut rigid = Vec::new();
        for (placement_i, placement) in plan.placements.iter().enumerate() {
            let slot = placement.lighting_slot.unwrap_or(placement_i);
            if smodel_vis_skips_slot(vis, slot) {
                continue;
            }
            let Some(mesh) = plan.meshes.get(placement.mesh) else {
                continue;
            };
            let mut direct = false;
            for lod in 0..4 {
                if mesh.surfaces_by_lod[lod].is_empty() {
                    continue;
                }
                if smodel_lod_path(mesh, lod) == Some(lighting_iw4::SmodelSurfPath::Rigid) {
                    if let Some(pick) =
                        smodel_descriptor_pick(placement_i, placement, plan, lighting, lod as u8)
                    {
                        rigid.push(pick);
                    }
                } else {
                    direct = true;
                }
            }
            if direct {
                list.root_skinned.push(placement_i);
            }
        }
        emit_smodel_items(&mut list.root_rigid_items, plan, &rigid, catalog);
    }
    true
}

fn smodel_descriptor_pick(
    placement_i: usize,
    placement: &SmodelPlacement,
    plan: &SmodelGpuPlan,
    lighting: Option<&WorldSmodelLighting>,
    lod: u8,
) -> Option<SmodelLodPick> {
    let handle = if placement.lit {
        let slot = placement.lighting_slot?;
        let h = lighting
            .and_then(|l| l.handles.get(slot).copied())
            .unwrap_or(0);
        if h == 0 {
            return None;
        }
        u32::from(h)
    } else {
        0
    };
    let packed_lighting = placement.packed_lighting.or_else(|| {
        placement
            .lighting_slot
            .and_then(|slot| lighting.and_then(|l| l.packed_lighting_for_slot(slot)))
    });
    let mesh = plan.meshes.get(placement.mesh)?;
    let lod_surfs = mesh
        .surfaces_by_lod
        .get(usize::from(lod))
        .map(|v| v.as_slice())
        .unwrap_or(&[]);
    if lod_surfs.is_empty() {
        return None;
    }
    let vis_slot = placement.lighting_slot.unwrap_or(placement_i);
    let _smodel_index = u16::try_from(vis_slot).ok()?;
    Some(SmodelLodPick {
        placement: placement_i as u32,
        mesh: placement.mesh as u32,
        lod,
        lighting_handle: handle,
        packed_lighting,
    })
}

fn static_row<'a>(
    world: &'a [RetainedDrawItem],
    smodel: &'a [RetainedDrawItem],
    index: u32,
) -> &'a RetainedDrawItem {
    let index = index as usize;
    if index < world.len() {
        &world[index]
    } else {
        &smodel[index - world.len()]
    }
}

fn materialize_world_runs(world: &mut [RetainedDrawItem], ordered: &[u32], table: &mut Vec<u16>) {
    table.clear();
    for &index in ordered {
        let Some(item) = world.get_mut(index as usize) else {
            continue;
        };
        let RetainedDrawKind::World {
            surf,
            run,
            world_from_local,
            bsp_kind,
            bsp_run_first,
            setup_key_changed,
            brush_model,
            ..
        } = item.kind
        else {
            continue;
        };
        let run = run.max(1);
        let run_off = table.len() as u32;
        for offset in 0..run {
            table.push(
                surf.checked_add(offset)
                    .unwrap_or_else(|| panic!("world draw run exceeds the u16 surface domain")),
            );
        }
        item.kind = RetainedDrawKind::World {
            surf,
            run,
            run_off,
            bsp_kind,
            bsp_run_first,
            setup_key_changed,
            world_from_local,
            brush_model,
        };
    }
}

fn emit_world_static_lane(
    list: &mut StaticDrawLane,
    world_list: &[WorldDrawItem],
    world_plan: Option<&crate::assemble::drawsurf::WorldDrawGpuPlan>,
    scene: Option<&WorldScene>,
    catalog: &crate::assemble::drawsurf::material_runtime::RuntimeMaterialCatalog,
) {
    for item in world_list {
        let surface_samplers = world_plan
            .and_then(|plan| plan.surface_sampler_inputs.get(usize::from(item.surf)))
            .copied()
            .unwrap_or_else(render_gpu::contracts::SurfaceSamplerInputs::default);
        let kind = match item.kind {
            crate::prepare::scene::world::WorldDrawItemKind::Bsp(kind) => {
                RetainedDrawKind::bsp_world(
                    item.surf,
                    item.run,
                    bsp_lane(kind),
                    item.surf,
                    item.setup_key_changed,
                )
            }
            crate::prepare::scene::world::WorldDrawItemKind::BModel => {
                let Some((model, pose)) =
                    scene
                        .and_then(|scene| scene.cull.as_ref())
                        .and_then(|cull| {
                            bmodel_owner_for_surf(
                                item.surf,
                                &cull.brush_models,
                                &cull.bmodel_world_from_local,
                            )
                        })
                else {
                    continue;
                };
                RetainedDrawKind::brush_world(item.surf, model, pose)
            }
        };

        let world_rank = world_surface_rank(
            scene.and_then(|scene| scene.cull.as_ref()),
            usize::from(item.surf),
            item.key,
            catalog,
        );
        list.world_items.push(with_catalog(
            item.key,
            world_rank,
            kind,
            surface_samplers,
            catalog,
        ));
    }
}

fn same_rigid_variant_group(a: &RetainedDrawItem, b: &RetainedDrawItem) -> bool {
    if a.key != b.key
        || a.material_rank != b.material_rank
        || a.material_id != b.material_id
        || a.surface_samplers != b.surface_samplers
        || a.camera_region != b.camera_region
    {
        return false;
    }
    match (a.kind, b.kind) {
        (
            RetainedDrawKind::Smodel {
                placement: ap,
                visibility_slot: av,
                material: am,
                lighting_handle: ah,
                packed_lighting: al,
                world_from_local: at,
                owner_world_from_local: ao,
                stream: Some(lighting_iw4::SmodelSurfPath::Rigid),
                ..
            },
            RetainedDrawKind::Smodel {
                placement: bp,
                visibility_slot: bv,
                material: bm,
                lighting_handle: bh,
                packed_lighting: bl,
                world_from_local: bt,
                owner_world_from_local: bo,
                stream: Some(lighting_iw4::SmodelSurfPath::Rigid),
                ..
            },
        ) => ap == bp && av == bv && am == bm && ah == bh && al == bl && at == bt && ao == bo,
        _ => false,
    }
}

/// Form one immutable material/owner row per ordinal, with geometry chosen
/// by the GPU. Sorting here is the same stable source ordering used by the
/// camera lane, before any dynamic rows are merged.
fn collapse_rigid_variants(items: &mut Vec<RetainedDrawItem>) {
    items.sort_by_key(|item| (item.host_sort_key(), retained_draw_order_tie(&item.kind)));
    let mut input = std::mem::take(items).into_iter().peekable();
    while let Some(first) = input.next() {
        if !matches!(
            first.kind,
            RetainedDrawKind::Smodel {
                stream: Some(lighting_iw4::SmodelSurfPath::Rigid),
                ..
            }
        ) {
            items.push(first);
            continue;
        }
        let mut variants: [Vec<RetainedDrawItem>; 4] = Default::default();
        let mut push = |item: RetainedDrawItem| {
            let RetainedDrawKind::Smodel { lod, .. } = item.kind else {
                unreachable!()
            };
            variants[usize::from(lod)].push(item);
        };
        push(first);
        while input
            .peek()
            .is_some_and(|next| same_rigid_variant_group(&first, next))
        {
            push(input.next().expect("peeked variant"));
        }
        if variants.iter().filter(|lane| !lane.is_empty()).count() <= 1 {
            items.extend(variants.into_iter().flatten());
            continue;
        }
        let count = variants.iter().map(Vec::len).max().unwrap_or(0);
        let mut lanes = variants.map(Vec::into_iter);
        for _ in 0..count {
            let mut surfaces = [u32::MAX; 4];
            let mut representative: Option<RetainedDrawItem> = None;
            for (lod, lane) in lanes.iter_mut().enumerate() {
                let Some(item) = lane.next() else {
                    continue;
                };
                let RetainedDrawKind::Smodel { surface, .. } = item.kind else {
                    unreachable!()
                };
                surfaces[lod] = surface;
                if representative
                    .as_ref()
                    .is_none_or(|rep| retained_draw_order_tie(&rep.kind) > surface)
                {
                    representative = Some(item);
                }
            }
            let mut item = representative.expect("variant slot");
            if let RetainedDrawKind::Smodel { lod_surfaces, .. } = &mut item.kind {
                *lod_surfaces = Some(surfaces);
            }
            items.push(item);
        }
    }
}

fn emit_smodel_items(
    items: &mut Vec<RetainedDrawItem>,
    plan: &SmodelGpuPlan,
    picks: &[SmodelLodPick],
    catalog: &crate::assemble::drawsurf::material_runtime::RuntimeMaterialCatalog,
) {
    let mut destinations = Vec::new();
    for pick in picks {
        let Some(placement) = plan.placements.get(pick.placement as usize) else {
            continue;
        };
        let Some(mesh) = plan.meshes.get(placement.mesh) else {
            continue;
        };
        let source = SmodelBucketEmitSource {
            placement: pick.placement,
            lod: pick.lod,
            world_from_local: placement.world_from_local,
            lighting_handle: pick.lighting_handle,
            packed_lighting: pick.packed_lighting,
            pass: SmodelDestinationPass::Colour,
        };
        SmodelDestinationWriter {
            smodel_plan: plan,
            catalog,
            out: &mut destinations,
        }
        .expand(source, smodel_lod_path(mesh, usize::from(pick.lod)));
    }
    for destination in destinations {
        items.push(destination.into_item(catalog));
    }
}

fn compose_static_lanes(list: &mut StaticDrawLane) {
    let world = &list.world_items;
    let smodel = &list.smodel_items;
    let n = u32::try_from(world.len() + smodel.len()).expect("static draw row index exceeds u32");
    list.ordered.clear();
    list.ordered.extend(0..n);
    list.ordered.sort_unstable_by_key(|&index| {
        let row = static_row(world, smodel, index);
        (
            row.host_sort_key(),
            retained_draw_order_tie(&row.kind),
            index,
        )
    });
    materialize_world_runs(
        &mut list.world_items,
        &list.ordered,
        &mut list.world_run_surfs,
    );
    list.colour.clear();
    list.emissive.clear();
    list.distortion.clear();
    list.world_owner.clear();
    list.smodel_owner.clear();
    use crate::assemble::drawsurf::FrameProductKind;
    for &index in &list.ordered {
        let item = static_row(&list.world_items, &list.smodel_items, index);
        match item.kind {
            RetainedDrawKind::World { surf, .. } => {
                list.world_owner.entry(surf).or_insert(index);
                list.distortion.push(index);
            }
            RetainedDrawKind::Smodel {
                placement,
                lod,
                surface,
                lod_surfaces,
                ..
            } => {
                if let Some(surfaces) = lod_surfaces {
                    for (lod, surface) in surfaces.into_iter().enumerate() {
                        if surface != u32::MAX {
                            list.smodel_owner
                                .entry((placement, lod as u8, surface))
                                .or_insert(index);
                        }
                    }
                } else {
                    list.smodel_owner
                        .entry((placement, lod, surface))
                        .or_insert(index);
                }
            }
            _ => {}
        }
        match crate::assemble::drawsurf::frame_product_kind_for_camera_region(item.camera_region) {
            Some(FrameProductKind::Colour) => list.colour.push(index),
            Some(FrameProductKind::Emissive) => list.emissive.push(index),
            Some(_) | None => {}
        }
    }
    list.membership_revision = list.membership_revision.wrapping_add(1);
}

pub(crate) fn rebuild_static_draw_lane_into(
    frontend: &crate::RenderFrontendState,
    list: &mut StaticDrawLane,
    scene_state: &crate::scene::RenderSceneState,
) {
    let _post_rebuild = perf::span!("post_rebuild", "iw4l.render");
    let world_plan = frontend.world_draw_gpu_plan.as_ref();
    let scene = frontend.world_scene.as_ref();
    let smodel_plan = frontend.smodel_gpu_plan.as_ref();
    let lighting = frontend.world_smodel_lighting.as_ref();
    let dpvs = &frontend.dpvs_frame_visibility;
    let prepared = &scene_state.prepared_scene_view;
    let lod_ramp = &frontend.lod_ramp_dvar;
    let runtime = &frontend.material_generation;
    let smodel_vis = dpvs.smodel_vis.as_slice();
    let world_list = scene.and_then(|s| s.cull.as_ref()).map(|c| &c.draws);
    let world_id = world_list.map_or(0, |list| list.content_id);
    let vis_id = dpvs.smodel_vis_id;
    let eye = prepared.ready.then_some(prepared.eye);
    let lod_args = lod_ramp.args();
    let eye_key = lod_args.view_key(eye.map(|eye| eye.to_array()));
    let generation_hold = list.generation_id == runtime.catalog.generation_id();
    let root = dpvs.gpu_smodel_candidates.as_ref();
    let root_changed = if let Some(vis) = root {
        refresh_root_picks(
            list,
            smodel_plan,
            vis,
            lighting,
            dpvs.gpu_smodel_revision,
            generation_hold,
            &runtime.catalog,
        )
    } else if list.root_revision.take().is_some() {
        list.root_rigid_items.clear();
        list.root_skinned.clear();
        true
    } else {
        false
    };
    let reuse = !root_changed
        && (root.is_none() || list.root_skinned.is_empty())
        && static_list_reusable(
            list.last_static.as_ref(),
            world_id,
            vis_id,
            &eye_key,
            generation_hold,
            !list.ordered.is_empty(),
        );
    list.generation_id = runtime.catalog.generation_id();
    if !reuse {
        let world_hold = world_static_reusable(
            list.last_static.as_ref().map(|(world, _, _)| *world),
            world_id,
            generation_hold,
        );
        let cull_dists = scene
            .and_then(|scene| scene.cull.as_ref())
            .map(|cull| cull.static_model_cull_dists.as_slice())
            .unwrap_or(&[]);
        let smodel_picks = collect_smodel_lod_picks(
            smodel_plan,
            smodel_vis,
            cull_dists,
            &WorldEyes::new(scene, eye),
            &lod_args,
            lighting,
            std::mem::take(&mut list.smodel_pick_scratch),
            root.map(|_| list.root_skinned.as_slice()),
            root.and_then(|_| {
                scene.and_then(|s| s.cull.as_ref()).map(|c| {
                    (
                        c.static_model_bounds.as_ref(),
                        dpvs.frustum_planes.as_slice(),
                    )
                })
            }),
        );
        let smodel_hold = !root_changed
            && generation_hold
            && list.last_static.is_some()
            && smodel_descriptors_reusable(Some(list.last_smodel_picks.as_slice()), &smodel_picks);
        if !(world_hold && smodel_hold) {
            if !world_hold {
                list.world_items.clear();
                list.world_run_surfs.clear();
            }
            if !smodel_hold {
                list.smodel_items.clear();
                list.last_smodel_picks.clear();
            }
            if !world_hold {
                emit_world_static_lane(
                    list,
                    world_list.map_or(&[], |l| l.items.as_slice()),
                    world_plan,
                    scene,
                    &runtime.catalog,
                );
            }
            if !smodel_hold && let Some(plan) = smodel_plan {
                list.last_smodel_picks.extend_from_slice(&smodel_picks);
                if root.is_some() && list.root_skinned.is_empty() {
                    // With no view-dependent picks this list lasts until the root changes.
                    std::mem::swap(&mut list.smodel_items, &mut list.root_rigid_items);
                } else {
                    list.smodel_items.extend_from_slice(&list.root_rigid_items);
                }
                emit_smodel_items(
                    &mut list.smodel_items,
                    plan,
                    &smodel_picks,
                    &runtime.catalog,
                );
                if root.is_some() {
                    collapse_rigid_variants(&mut list.smodel_items);
                }
            }
            compose_static_lanes(list);
        }
        list.smodel_pick_scratch = smodel_picks;
    }
    list.last_static = Some((world_id, vis_id, eye_key));
}
