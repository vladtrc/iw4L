use super::bmodel_owner_for_surf;
use super::common::{
    retained_draw_order_tie, with_catalog, world_surface_rank,
};
use super::smodel::{
    SmodelBucketEmitSource, SmodelDestinationPass, SmodelDestinationWriter, smodel_lod_path,
    smodel_vis_skips_slot,
};
use crate::prepare::scene::world::WorldDrawItem;
use crate::assemble::drawsurf::tess::smodel::{
    LodRampArgs, SmodelGpuPlan, SmodelPlacement, smodel_camera_lod,
};
use crate::prepare::scene::cull::{WorldEyes, smodel_cull_dist_skips_slot};
use crate::prepare::scene::smodel_lighting::WorldSmodelLighting;
use crate::prepare::scene::world::WorldScene;
use glam::prelude::*;
use render_frame::{BspCameraLane, RetainedDrawItem, RetainedDrawKind};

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

    static_items: Vec<RetainedDrawItem>,

    world_items: Vec<RetainedDrawItem>,

    smodel_items: Vec<RetainedDrawItem>,

    last_smodel_picks: Vec<SmodelLodPick>,
    smodel_pick_scratch: Vec<SmodelLodPick>,

    pub(crate) world_run_surfs: Vec<u16>,

    pub(crate) membership_revision: u64,



}

impl StaticDrawLane {
    pub(crate) fn items(&self) -> &[RetainedDrawItem] {
        &self.static_items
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
        indices.iter().map(|&index| &self.static_items[index as usize])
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
) -> Vec<SmodelLodPick> {
    picks.clear();
    let Some(plan) = plan else {
        return picks;
    };
    for (placement_i, placement) in plan.placements.iter().enumerate() {
        let vis_slot = placement.lighting_slot.unwrap_or(placement_i);
        if smodel_vis_skips_slot(smodel_vis, vis_slot) {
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
        if let Some(pick) = smodel_descriptor_pick(
            placement_i,
            placement,
            plan,
            lighting,
            eyes.at(placement.origin),
            lod_args,
        ) {
            picks.push(pick);
        }
    }
    picks
}

fn smodel_descriptor_pick(
    placement_i: usize,
    placement: &SmodelPlacement,
    plan: &SmodelGpuPlan,
    lighting: Option<&WorldSmodelLighting>,
    eye: Option<Vec3>,
    lod_args: &LodRampArgs,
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
    let lod = smodel_camera_lod(mesh.lod, placement.origin, placement.scale, eye, lod_args)?;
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

fn materialize_world_runs(items: &mut Vec<RetainedDrawItem>, table: &mut Vec<u16>) {
    table.clear();
    for item in items {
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
            .unwrap_or_else(render_frame::SurfaceSamplerInputs::default);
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

fn emit_smodel_static_lane(
    list: &mut StaticDrawLane,
    plan: &SmodelGpuPlan,
    picks: &[SmodelLodPick],
    catalog: &crate::assemble::drawsurf::material_runtime::RuntimeMaterialCatalog,
) {
    let mut destinations = Vec::new();
    list.last_smodel_picks.clear();
    list.last_smodel_picks.extend_from_slice(picks);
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
        }.expand(source, smodel_lod_path(mesh, usize::from(pick.lod)));
    }
    for destination in destinations {
        list.smodel_items.push(destination.into_item(catalog));
    }
}

fn compose_static_lanes(list: &mut StaticDrawLane) {
    list.static_items.clear();
    list.static_items.extend_from_slice(&list.world_items);
    list.static_items.extend_from_slice(&list.smodel_items);
    let sort_key = |i: &RetainedDrawItem| (i.host_sort_key(), retained_draw_order_tie(&i.kind));
    // The serial unstable sort is authoritative for equal keys. Sorting in
    // parallel first and retrying on ties repeats the entire rebuild.
    list.static_items.sort_unstable_by_key(sort_key);
    materialize_world_runs(&mut list.static_items, &mut list.world_run_surfs);
    list.colour.clear();
    list.emissive.clear();
    list.distortion.clear();
    use crate::assemble::drawsurf::FrameProductKind;
    for (index, item) in list.static_items.iter().enumerate() {
        let index = u32::try_from(index).expect("static draw row index exceeds u32");
        if matches!(item.kind, RetainedDrawKind::World { .. }) {
            list.distortion.push(index);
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
    let reuse = static_list_reusable(
        list.last_static.as_ref(),
        world_id,
        vis_id,
        &eye_key,
        generation_hold,
        !list.static_items.is_empty(),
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
        );
        let smodel_hold = generation_hold
            && list.last_static.is_some()
            && smodel_descriptors_reusable(
                Some(list.last_smodel_picks.as_slice()),
                &smodel_picks,
            );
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
                emit_world_static_lane(list, world_list.map_or(&[], |l| l.items.as_slice()), world_plan, scene, &runtime.catalog);
            }
            if !smodel_hold && let Some(plan) = smodel_plan {
                emit_smodel_static_lane(
                    list,
                    plan,
                    &smodel_picks,
                    &runtime.catalog,
                );
            }
            compose_static_lanes(list);
        }
        list.smodel_pick_scratch = smodel_picks;
    }
    list.last_static = Some((world_id, vis_id, eye_key));
}
