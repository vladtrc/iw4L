use frame::collections::HashSet;

use dpvs_iw4::{
    CellClipPlanes, DpvsPlanes, GfxDrawSurf, VisBits, WalkScratch, bsp_draw_surf_run_continues,
    bsp_draw_surf_setup_key, smodel_cull_dist_hides, words_for_bits,
};
use glam::prelude::*;

use crate::prepare::scene::world::{
    WorldAtlasLayer, WorldDpvs, WorldDrawItem, WorldDrawItemKind, WorldDrawItems, WorldScene,
};

#[derive(Clone, Debug, Default)]
pub struct DpvsFrameVisibility {
    pub submitted_batches: u32,
    pub g0_world_n: u32,
    pub smodel_vis: Vec<u8>,
    pub smodel_vis_id: u64,
    pub(crate) gpu_smodel_candidates: Option<std::sync::Arc<Vec<u8>>>,
    pub(crate) gpu_smodel_revision: u64,
    pub frustum_planes: Vec<[f32; 4]>,
    pub cell_vis: Vec<u32>,
    pub cell_vis_count: usize,
    pub cell_clips: Vec<CellClipPlanes>,
    pub cell_clip_visits: Vec<(u32, CellClipPlanes)>,
}

#[derive(Debug)]
pub(crate) struct GpuStaticCandidates {
    draw_len: usize,
    draw_id: u64,
    submitted_batches: u32,
    g0_world_n: u32,
    pub(crate) model_vis: std::sync::Arc<Vec<u8>>,
    model_revision: u64,
}

/// Conservative static candidate union, built once for the admitted world.
/// The camera GPU pass owns frustum/occlusion visibility; authored cell
/// visibility is still published for unrelated portal/lighting consumers.
///
/// This is a table scan, not an AABB walk: an empty frustum would admit the
/// same rows by traversing the tree to do no clipping.
pub(crate) fn admit_all_static_surfaces(dpvs: &WorldDpvs, out: &mut [u8]) {
    let table_len = dpvs.sorted_surf_index.len();
    for cell in 0..dpvs.cell_count {
        let (start, count) = dpvs.aabb_trees.get(cell).map_or((0, 0), |tree| {
            tree.first().map_or_else(
                || {
                    dpvs.cell_roots
                        .get(cell)
                        .map_or((0, 0), |root| (root.start, root.count))
                },
                |root| (root.start_surf, root.surface_count),
            )
        });
        let start = usize::from(start);
        for &surf in &dpvs.sorted_surf_index
            [start.min(table_len)..(start + usize::from(count)).min(table_len)]
        {
            if let Some(slot) = out.get_mut(usize::from(surf)) {
                *slot = 1;
            }
        }
    }
    for row in &dpvs.generated_surfaces {
        if row.cells.iter().any(|&cell| cell < dpvs.cell_count)
            && dpvs.surface_bounds.get(row.surface).is_some()
            && let Some(slot) = out.get_mut(row.surface)
        {
            *slot = 1;
        }
    }
    for &surf in &dpvs.sky_start_surfs {
        if let Some(slot) = out.get_mut(surf as usize) {
            *slot = 1;
        }
    }
}

/// Publishes every present model. GPU culling treats missing or invalid
/// authored bounds as unbounded and conservatively keeps those rows visible.
pub(crate) fn admit_retained_static_smodels(present: &[bool], out: &mut [u8]) {
    for (slot, slot_out) in out.iter_mut().enumerate() {
        *slot_out = u8::from(present.get(slot) == Some(&true));
    }
}

/// The eye as each world of a projectile_flight atlas sees it: carried through the
/// doors into the world whose slab holds the model. Outside an atlas every
/// model sees the eye itself.
#[derive(Clone, Debug, Default)]
pub(crate) struct WorldEyes {
    eye: Option<Vec3>,
    by_world: Vec<Vec<Vec3>>,
}

impl WorldEyes {
    pub(crate) fn new(scene: Option<&WorldScene>, eye: Option<Vec3>) -> Self {
        let by_world = match (scene, eye) {
            (Some(scene), Some(eye)) if !scene.portal_pairs.is_empty() => {
                let Some(view) = scene.portal_view.as_ref() else {
                    return Self {
                        eye: Some(eye),
                        by_world: Vec::new(),
                    };
                };
                (0..scene.portal_worlds)
                    .map(|world| {
                        view.draw_views(world)
                            .into_iter()
                            .filter_map(|tag| {
                                view.eye_in(usize::from(tag - 1), eye.to_array())
                                    .map(Vec3::from_array)
                            })
                            .collect()
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        Self { eye, by_world }
    }

    /// The eye a model at `origin` is measured from; `None` when no door
    /// leads to its world.
    pub(crate) fn at(&self, origin: [f32; 3]) -> Option<Vec3> {
        if self.by_world.is_empty() {
            return self.eye;
        }
        let world = asset_core::atlas::WorldLayout.world_at(origin).0;
        self.by_world.get(world)?.iter().copied().min_by(|a, b| {
            a.distance_squared(Vec3::from_array(origin))
                .total_cmp(&b.distance_squared(Vec3::from_array(origin)))
        })
    }
}

pub(crate) fn smodel_cull_dist_skips_slot(
    cull_dists: &[u16],
    slot: usize,
    origin: [f32; 3],
    eye: Option<Vec3>,
    scale_last: Option<f32>,
) -> bool {
    let Some(eye) = eye else {
        return false;
    };
    let cull_dist = cull_dists.get(slot).copied().unwrap_or(0);
    let dx = eye.x - origin[0];
    let dy = eye.y - origin[1];
    let dz = eye.z - origin[2];
    smodel_cull_dist_hides(cull_dist, dx * dx + dy * dy + dz * dz, scale_last)
}

#[derive(Default)]
pub struct PortalCullScratch {
    walk: Box<WalkScratch>,
    words: Vec<u32>,
}

struct PortalCellVisibility {
    planes: Vec<[f32; 4]>,
    cell: Option<usize>,
    clips: Vec<Vec<CellClipPlanes>>,
}

struct PortalCullFrame<'a> {
    scratch: &'a mut PortalCullScratch,
    cells: Vec<Option<PortalCellVisibility>>,
}

fn limit_portal_range(depth: u8, eye: Vec3, forward: Vec3, planes: &mut [[f32; 4]]) -> Option<f32> {
    if depth < 2 || planes.len() < 2 {
        return None;
    }
    let forward = forward.try_normalize()?;
    let range = 1500.0 / f32::from(depth);
    let far = Vec4::from_array(planes[1]);
    let denominator = -far.truncate().dot(forward);
    let distance = far.dot(eye.extend(1.0));
    if denominator > 0.0 && distance / denominator <= range {
        return Some(distance / denominator);
    }
    planes[1] = (-forward).extend(forward.dot(eye) + range).to_array();
    Some(range)
}

fn walk_portal_cells(
    dpvs: &WorldDpvs,
    view: &render_gpu::contracts::PortalView,
    index: usize,
    pvs: &crate::scene::LockPvsView,
    scratch: &mut PortalCullScratch,
) -> Option<PortalCellVisibility> {
    let eye = pvs.eye.to_array();
    let forward = pvs.forward;
    let frustum = pvs.frustum_planes.as_slice();
    let matrix = view.moves.get(index).copied().flatten()?;
    let mut planes = view.clip_planes_in(index, eye, frustum)?;
    let virtual_eye = view.eye_in(index, eye)?;
    let depth = view.view_depth(index)?;
    let direction = matrix
        .inverse()
        .transform_vector3(forward.as_dvec3())
        .as_vec3();
    let _ = limit_portal_range(depth, Vec3::from_array(virtual_eye), direction, &mut planes);
    let seed = if view
        .plan
        .as_ref()
        .is_some_and(|p| p.settings.only.is_some())
    {
        virtual_eye
    } else {
        view.seed_in(index, eye)?
    };
    let native = DpvsPlanes {
        planes: &dpvs.planes,
        nodes: &dpvs.nodes,
        cell_count: dpvs.cell_count as u32,
    };
    let cell = native
        .cell_for_point(seed)
        .or_else(|| native.cell_for_point(virtual_eye));
    scratch
        .words
        .resize(words_for_bits(dpvs.cell_count.max(1)), 0);
    scratch.words.fill(0);
    let mut bits = VisBits::new(&mut scratch.words);
    let mut clips = vec![Vec::new(); dpvs.cell_count];
    if let Some(cell) = cell {
        scratch.walk.visit_cells(
            dpvs,
            dpvs_iw4::PortalWalkView {
                camera_cell: cell,
                eye: virtual_eye,
                view_plane: dpvs_iw4::dpvs_view_plane(direction.to_array(), virtual_eye),
                clip_planes: &planes,
                bevels: None,
            },
            0,
            &mut bits,
            None,
            Some(&mut |cell: usize, planes: &CellClipPlanes| clips[cell].push(*planes)),
        );
    } else {
        for cell in 0..dpvs.cell_count {
            bits.set(cell);
        }
    }
    Some(PortalCellVisibility {
        planes,
        cell,
        clips,
    })
}

impl PortalCullFrame<'_> {
    fn admit_aperture(
        &mut self,
        host: &WorldDpvs,
        layers: &[WorldAtlasLayer],
        view: &render_gpu::contracts::PortalView,
        opening: usize,
        pvs: &crate::scene::LockPvsView,
    ) -> bool {
        if view.shared {
            // Native room connectivity cannot occlude an overlapping map.
            return true;
        }
        let cache = &mut self.cells;
        let scratch = &mut *self.scratch;
        let aperture = view.openings[opening];
        let parent = aperture.worlds[0];
        let world = view.worlds[parent];
        let dpvs = dpvs_for_world(host, layers, world);
        if world != 0 && std::ptr::eq(dpvs, host) {
            return true;
        }
        if cache.len() < view.worlds.len() {
            cache.resize_with(view.worlds.len(), || None);
        }
        if cache[parent].is_none() {
            cache[parent] = walk_portal_cells(dpvs, view, parent, pvs, scratch);
        }
        let Some(cells) = cache[parent].as_ref() else {
            return true;
        };
        let inverse = view.moves[parent].unwrap().inverse();
        let base = Vec3::from_array(aperture.base).as_dvec3();
        let across = Vec3::from_array(aperture.across).as_dvec3() * f64::from(aperture.width) * 0.5;
        let up = Vec3::from_array(aperture.up).as_dvec3() * f64::from(aperture.height);
        let winding = [
            base - across,
            base + across,
            base + across + up,
            base - across + up,
        ]
        .map(|p| inverse.transform_point3(p).as_vec3().to_array());
        // The aperture volume crosses the camera near plane during traversal.
        // Test its physical winding without that plane; retain ancestor exit planes.
        let aperture_planes = cells.planes.get(1..).unwrap_or(&[]);
        if !dpvs_iw4::winding_survives_planes(&winding, aperture_planes) {
            return false;
        }
        if cells.cell.is_none() {
            return true;
        }
        DpvsPlanes {
            planes: &dpvs.planes,
            nodes: &dpvs.nodes,
            cell_count: dpvs.cell_count as u32,
        }
        .winding_reaches_visible_cell(&winding, &mut |cell, fragment| {
            cells.clips.get(cell).is_some_and(|clips| {
                clips.iter().any(|clip| {
                    let planes = clip.as_slice();
                    let planes = if clip.frustum_plane_count > 0 {
                        planes.get(1..).unwrap_or(&[])
                    } else {
                        planes
                    };
                    dpvs_iw4::winding_survives_planes(fragment, planes)
                })
            })
        })
    }
}

pub fn apply_dpvs_cull(
    _frame: &frame::FrameState,
    net: &net::NetState,
    frontend: &mut crate::RenderFrontendState,
    scene_state: &mut crate::scene::RenderSceneState,
) {
    let Some(scene) = frontend.world_scene.as_mut() else {
        return;
    };
    let portal_controls = &scene_state.portal_controls;
    let presented = &net.presented;
    let scratch = &mut frontend.dpvs_portal_scratch;
    let stats = &mut frontend.dpvs_frame_visibility;
    let published_vis = &mut scene_state.published_cell_vis;
    let prepared = &scene_state.prepared_scene_view;
    let lock_pvs = &scene_state.r_lock_pvs;
    let _cull = perf::span!("cull", "iw4l.render");
    // Emit zeroes too: a frame without portals must not retain the previous
    // frame's plan counts in a trace viewer.
    let mut portal_counts = [0u32; 5];
    stats.frustum_planes.clear();
    stats.smodel_vis.clear();
    stats.smodel_vis_id = 0;
    stats.gpu_smodel_candidates = None;
    stats.gpu_smodel_revision = 0;
    stats.cell_vis.clear();
    stats.cell_vis_count = 0;
    stats.cell_clips.clear();
    stats.cell_clip_visits.clear();
    let visibility_revision = published_vis.revision.wrapping_add(1);
    *published_vis = crate::scene::PublishedCellVis {
        revision: visibility_revision,
        ..Default::default()
    };
    scene.portal_visibility.clear();
    scene.portal_view = None;
    let shared = matches!(scene.space, asset_core::world_frame::SceneSpace::Shared(_));
    let portal_space = scene.space.clone();
    let portaled = !scene.portal_pairs.is_empty();
    let portal_description = portaled.then(|| {
        (
            scene.portal_pairs.clone(),
            scene.portal_worlds,
            scene.portal_surfaces.clone(),
        )
    });
    let cull_ready = scene
        .cull
        .as_ref()
        .is_some_and(|cull| cull.batch_count > 0 || !cull.static_model_present.is_empty());
    let effective_settings = portal_controls.0;
    let Some(cull) = scene.cull.as_mut() else {
        return;
    };

    if !cull_ready {
        return;
    }
    if !prepared.ready {
        return;
    }

    let eye_pos = lock_pvs.dpvs_eye(&prepared);
    let eye = [eye_pos.x, eye_pos.y, eye_pos.z];
    let frustum = lock_pvs.dpvs_frustum(&prepared).to_vec();
    let forward = lock_pvs.dpvs_forward(&prepared);
    let (fov, aspect) = lock_pvs.dpvs_fov_aspect(&prepared);
    let pvs = crate::scene::LockPvsView {
        eye: eye_pos,
        forward,
        frustum_planes: frustum,
        portal_bevels: lock_pvs.dpvs_portal_bevels(&prepared),
        fov,
        aspect,
    };
    let mut portal_cull = PortalCullFrame {
        scratch,
        cells: Vec::new(),
    };
    let portal_view = portal_description.map(|(pairs, count, surfaces)| {
        render_gpu::contracts::PortalView::new_render_with_blocked(
            render_gpu::contracts::PortalAtlas {
                pairs: &pairs,
                world_count: count,
                surfaces,
                space: Some(&portal_space),
                camera_world: shared.then_some(prepared.physical_world),
            },
            render_gpu::contracts::PortalCamera {
                eye,
                clip_from_world: prepared.clip_from_world,
                viewport: [
                    prepared.scene_viewport.x as f32,
                    prepared.scene_viewport.y as f32,
                    prepared.scene_viewport.width as f32,
                    prepared.scene_viewport.height as f32,
                ],
            },
            effective_settings,
            presented.snapshot().map_or(&[], |s| {
                s.meta.world_objects.portal_blocked_exits.as_slice()
            }),
            &mut |view, opening| {
                portal_cull.admit_aperture(&cull.dpvs, &cull.atlas_layers, view, opening, &pvs)
            },
        )
    });
    let mut portal_max_depth = 0u8;
    if let Some(plan) = portal_view.as_ref().and_then(|view| view.plan.as_ref()) {
        portal_counts[4] = plan.culled_dpvs;
        portal_counts[0] = plan.selected.iter().filter(|&&selected| selected).count() as u32;
        for aperture in &plan.apertures {
            match aperture.fallback {
                Some(render_gpu::contracts::portal_plan::PortalFallback::Budget) => {
                    portal_counts[1] += 1
                }
                Some(render_gpu::contracts::portal_plan::PortalFallback::Depth) => {
                    portal_counts[2] += 1
                }
                Some(render_gpu::contracts::portal_plan::PortalFallback::Blocked) => {
                    portal_counts[3] += 1
                }
                Some(render_gpu::contracts::portal_plan::PortalFallback::Occluded) => {}
                None => portal_max_depth = portal_max_depth.max(aperture.depth),
            }
        }
    }
    perf::counter!(
        "portal_max_depth",
        "iw4l.render",
        f64::from(portal_max_depth)
    );
    perf::counter!("portal_views", "iw4l.render", f64::from(portal_counts[0]));
    perf::counter!(
        "portal_fallback_budget",
        "iw4l.render",
        f64::from(portal_counts[1])
    );
    perf::counter!(
        "portal_fallback_depth",
        "iw4l.render",
        f64::from(portal_counts[2])
    );
    perf::counter!(
        "portal_fallback_blocked",
        "iw4l.render",
        f64::from(portal_counts[3])
    );
    perf::counter!(
        "portal_culled_dpvs",
        "iw4l.render",
        f64::from(portal_counts[4])
    );
    let dpvs = &cull.dpvs;
    if dpvs.cell_count == 0 && !shared {
        return;
    }

    stats.frustum_planes.clone_from(&pvs.frustum_planes);

    let camera_world = portal_view
        .as_ref()
        .map_or(if shared { prepared.physical_world } else { 0 }, |view| {
            view.camera_world
        });
    let camera_dpvs = dpvs_for_world(dpvs, &cull.atlas_layers, camera_world);
    let cell_count = camera_dpvs.cell_count;
    let mut words = vec![
        0u32;
        words_for_bits(if shared {
            dpvs.cell_count.max(1)
        } else {
            cell_count.max(1)
        })
    ];
    // Static world/smodel draws stay 100% GPU-culled, while dynamic entities
    // (DynEnt, remote bodies, script models, brushes) consume `published_cell_vis`
    // to avoid posing, lighting, and submitting objects occluded behind walls.
    let vis_all = if !portaled && !shared && cell_count > 0 {
        let eye_cell = DpvsPlanes {
            planes: &camera_dpvs.planes,
            nodes: &camera_dpvs.nodes,
            cell_count: cell_count as u32,
        }
        .cell_for_point(eye);
        if let Some(cell) = eye_cell {
            let mut vis = VisBits::new(&mut words);
            portal_cull.scratch.walk.visit_cells(
                camera_dpvs,
                dpvs_iw4::PortalWalkView {
                    camera_cell: cell,
                    eye,
                    view_plane: dpvs_iw4::dpvs_view_plane(forward.to_array(), eye),
                    clip_planes: &pvs.frustum_planes,
                    bevels: pvs.portal_bevels.as_ref(),
                },
                0,
                &mut vis,
                None,
                None,
            );
            false
        } else {
            true
        }
    } else {
        true
    };

    cull.smodel_vis.clear();
    cull.smodel_vis.resize(cull.static_model_present.len(), 0);
    if let Some(held) = cull.gpu_static_candidates.as_ref() {
        stats.gpu_smodel_candidates = Some(std::sync::Arc::clone(&held.model_vis));
        stats.gpu_smodel_revision = held.model_revision;
        cull.smodel_vis.clone_from(held.model_vis.as_ref());
        cull.draws.items.truncate(held.draw_len);
        cull.draws.content_id = held.draw_id;
        cull.draws.static_id = held.draw_id;
        cull.draws.static_len = held.draw_len;
        let submitted_batches = held.submitted_batches;
        stats.g0_world_n = held.g0_world_n;
        stats.submitted_batches = submitted_batches;
        publish_smodel_vis(stats, &cull.smodel_vis);
        publish_cell_vis(
            stats,
            cull,
            published_vis,
            visibility_revision,
            camera_world,
            cell_count,
            vis_all,
            words.clone(),
            vec![crate::scene::PublishedCellView {
                view: 0,
                world: camera_world,
                shared,
                eye,
                words,
                cell_count,
                planes: pvs.frustum_planes.clone(),
                vis_all,
            }],
        );
        scene.portal_view = portal_view;
        perf::counter!("batches", "iw4l.render", f64::from(submitted_batches));
        return;
    }
    let mut broad = vec![0; cull.smodel_vis.len()];
    admit_retained_static_smodels(&cull.static_model_present, &mut broad);
    let mut revision = crate::assemble::drawsurf::list::CONTENT_ID_SEED;
    crate::assemble::drawsurf::list::mix_content_bytes(&mut revision, &broad);
    cull.smodel_vis.clone_from(&broad);
    let model_vis = std::sync::Arc::new(broad);
    stats.gpu_smodel_candidates = Some(std::sync::Arc::clone(&model_vis));
    stats.gpu_smodel_revision = revision;

    let surf_count = cull.surface_batch_ranges.len();
    cull.surface_vis.clear();
    cull.surface_vis.resize(surf_count, 0);
    cull.draws.items.clear();
    cull.draws.g0_surfs.clear();
    stats.g0_world_n = 0;

    admit_all_static_surfaces(dpvs, &mut cull.surface_vis);
    for layer in &cull.atlas_layers {
        let start = layer.surface_base;
        let end = start + layer.surface_count;
        if let Some(surfaces) = cull.surface_vis.get_mut(start..end) {
            admit_all_static_surfaces(&layer.dpvs, surfaces);
        }
        if let Some(smodels) = cull.smodel_vis.get_mut(layer.smodel_base..) {
            let present = cull
                .static_model_present
                .get(layer.smodel_base..)
                .unwrap_or(&[]);
            admit_retained_static_smodels(present, smodels);
        }
    }

    for range in dpvs.camera_ranges.iter() {
        cull.draws.append_camera_bsp_range(
            range,
            &mut cull.surface_vis,
            &cull.surface_draw_fields,
            &cull.capture.packed_draw_surfs,
            &cull.surface_materials,
        );
    }
    for layer in &cull.atlas_layers {
        let base = layer.surface_base as u32;
        for range in layer.dpvs.camera_ranges.iter() {
            cull.draws.append_camera_bsp_range(
                asset_world::CameraSurfRange {
                    kind: range.kind,
                    begin: base + range.begin,
                    end: base + range.end,
                },
                &mut cull.surface_vis,
                &cull.surface_draw_fields,
                &cull.capture.packed_draw_surfs,
                &cull.surface_materials,
            );
        }
    }
    let mut draw_items_id = crate::assemble::drawsurf::list::CONTENT_ID_SEED;
    crate::assemble::drawsurf::list::mix_content_id(
        &mut draw_items_id,
        cull.draws.items.len() as u64,
    );
    let batch_count = cull.batch_count as usize;
    cull.draws.static_surfaces.clear();
    cull.draws.static_surfaces.resize(surf_count, false);
    let mut batch_visible = vec![false; batch_count];
    for item in &cull.draws.items {
        mix_draw_item(&mut draw_items_id, item);
        for offset in 0..item.run {
            let surf_usize = usize::from(item.surf.saturating_add(offset));
            if let Some(slot) = cull.draws.static_surfaces.get_mut(surf_usize) {
                *slot = true;
            }
            let Some(&(batch, _s0, sc)) = cull.surface_batch_ranges.get(surf_usize) else {
                continue;
            };
            if sc == 0 {
                continue;
            }
            if let Some(slot) = batch_visible.get_mut(batch) {
                *slot = true;
            }
        }
    }
    let views = vec![crate::scene::PublishedCellView {
        view: 0,
        world: camera_world,
        shared,
        eye,
        words: words.clone(),
        cell_count,
        planes: pvs.frustum_planes.clone(),
        vis_all,
    }];
    publish_cell_vis(
        stats,
        cull,
        published_vis,
        visibility_revision,
        camera_world,
        cell_count,
        vis_all,
        words.clone(),
        views,
    );
    cull.draws.content_id = draw_items_id;
    cull.draws.static_id = draw_items_id;
    cull.draws.static_len = cull.draws.items.len();
    stats.g0_world_n = cull.draws.g0_surfs.len() as u32;

    let submitted_batches = batch_visible.iter().filter(|&&v| v).count() as u32;
    perf::counter!("batches", "iw4l.render", f64::from(submitted_batches));

    stats.submitted_batches = submitted_batches;
    publish_smodel_vis(stats, &cull.smodel_vis);
    let first = cull.gpu_static_candidates.is_none();
    cull.gpu_static_candidates = Some(GpuStaticCandidates {
        draw_len: cull.draws.items.len(),
        draw_id: cull.draws.content_id,
        submitted_batches,
        g0_world_n: stats.g0_world_n,
        model_vis,
        model_revision: stats.gpu_smodel_revision,
    });
    if first {
        diag::info!(
            World,
            "GPU retained static candidates: {} world runs, {} model candidates",
            cull.draws.items.len(),
            cull.smodel_vis.iter().filter(|&&value| value != 0).count()
        );
    }
    scene.portal_view = portal_view;
}

/// Admits the surfaces and static models of `dpvs`'s visible cells that the
/// frustum keeps, through each cell's AABB tree.
fn dpvs_for_world<'a>(
    host: &'a WorldDpvs,
    layers: &'a [WorldAtlasLayer],
    world: usize,
) -> &'a WorldDpvs {
    if world == 0 {
        host
    } else {
        layers
            .iter()
            .find(|layer| layer.world == world)
            .map_or(host, |layer| &layer.dpvs)
    }
}

fn publish_smodel_vis(stats: &mut DpvsFrameVisibility, smodel_vis: &[u8]) {
    stats.smodel_vis.clear();
    stats.smodel_vis.extend_from_slice(smodel_vis);
    let mut id = crate::assemble::drawsurf::list::CONTENT_ID_SEED;
    crate::assemble::drawsurf::list::mix_content_bytes(&mut id, smodel_vis);
    stats.smodel_vis_id = id;
}

#[allow(clippy::too_many_arguments)]
fn publish_cell_vis(
    stats: &mut DpvsFrameVisibility,
    cull: &mut crate::prepare::scene::world::WorldCull,
    published_vis: &mut crate::scene::PublishedCellVis,
    revision: u64,
    world: usize,
    cell_count: usize,
    vis_all: bool,
    words: Vec<u32>,
    views: Vec<crate::scene::PublishedCellView>,
) {
    stats.cell_vis.clone_from(&words);
    stats.cell_vis_count = cell_count;
    cull.cell_vis_world = world;
    cull.cell_vis.clone_from(&words);
    cull.cell_vis_all = vis_all;
    *published_vis = crate::scene::PublishedCellVis {
        revision,
        world,
        views,
        words,
        cell_count,
        vis_all,
    };
}

pub fn log_script_model_gaps_once(
    frontend: &mut crate::RenderFrontendState,
    scene_state: &crate::scene::RenderSceneState,
) {
    let props = &scene_state.script_models;
    let done = &mut frontend.logged_script_model_gaps;
    if *done {
        return;
    }
    let tagged: Vec<&str> = props
        .iter()
        .map(|entry| entry.instance.metadata.gameobject.as_str())
        .filter(|name| !name.is_empty())
        .collect();
    if tagged.is_empty() {
        return;
    }
    *done = true;
    let count = tagged.len();
    let mut names = tagged;
    names.sort_unstable();
    names.dedup();
    diag::info!(
        World,
        "script_model gameobjects after _gameobjects::main: {} props kept, tags={:?}",
        count,
        names
    );
}

impl WorldDrawItems {
    pub(crate) fn append_camera_bsp_range(
        &mut self,
        range: asset_world::CameraSurfRange,
        surface_vis: &mut [u8],
        surfaces: &[asset_world::SurfaceDrawFields],
        draw_surfs: &[GfxDrawSurf],
        surface_materials: &[Option<assets::MaterialIndex>],
    ) {
        let asset_world::CameraSurfRange { kind, begin, end } = range;
        if end < begin {
            return;
        }
        let (Ok(begin_i), Ok(end_i)) = (usize::try_from(begin), usize::try_from(end)) else {
            return;
        };
        if end_i > surface_vis.len() || end_i > surfaces.len() || end_i > draw_surfs.len() {
            return;
        }

        let mut previous_key = None;
        let mut run_start = None;
        let mut previous_surf = begin_i;
        let mut flush = |first: usize, last: usize, previous_key: &mut Option<_>| {
            let (Ok(surf), Ok(run), Ok(_)) = (
                u16::try_from(first),
                u16::try_from(last - first + 1),
                u16::try_from(last),
            ) else {
                return;
            };
            let draw = draw_surfs[first];
            let setup_key = bsp_draw_surf_setup_key(draw);
            self.items.push(WorldDrawItem {
                key: draw.packed,
                surf,
                run,
                kind: WorldDrawItemKind::Bsp(kind),
                setup_key_changed: previous_key.is_some_and(|previous| previous != setup_key),
            });
            *previous_key = Some(setup_key);
        };
        let material = |surf: usize| surface_materials.get(surf).copied().flatten();
        for surf in begin_i..end_i {
            if surface_vis[surf] != 0 && draw_surfs[surf].packed == 0 {
                surface_vis[surf] = 0;
                if let Ok(surf) = u16::try_from(surf) {
                    self.g0_surfs.push(surf);
                }
            }
            if surface_vis[surf] == 0 {
                if let Some(first) = run_start.take() {
                    flush(first, previous_surf, &mut previous_key);
                }
                continue;
            }
            if let Some(first) = run_start
                && (material(first) != material(surf)
                    || !bsp_draw_surf_run_continues(
                        surfaces[previous_surf],
                        draw_surfs[previous_surf],
                        surfaces[surf],
                        draw_surfs[surf],
                    ))
            {
                flush(first, previous_surf, &mut previous_key);
                run_start = None;
            }
            run_start.get_or_insert(surf);
            previous_surf = surf;
        }
        if let Some(first) = run_start {
            flush(first, previous_surf, &mut previous_key);
        }
    }
}

pub(crate) fn packed_world_colour_key(
    cull: &crate::prepare::scene::world::WorldCull,
    surf: usize,
    baked_material_keys: &[Option<u64>],
    batch_primary_lights: &[u8],
) -> Option<u64> {
    let material_asset_id = cull.surface_materials.get(surf).copied().flatten()?;
    if let Some(word) = cull
        .capture
        .packed_draw_surfs
        .get(surf)
        .copied()
        .filter(|word| word.packed != 0)
    {
        return Some(word.packed);
    }
    let packed = baked_material_keys
        .get(material_asset_id.order())
        .copied()
        .flatten()?;
    let scene_light_index = if surf < cull.surface_primary_lights.len() {
        cull.surface_primary_lights[surf]
    } else {
        cull.surface_batch_ranges
            .get(surf)
            .and_then(|&(batch, _, _)| batch_primary_lights.get(batch).copied())
            .unwrap_or(0)
    };
    Some(crate::assemble::drawsurf::with_scene_light_index(
        packed,
        scene_light_index,
    ))
}

pub(crate) fn append_bmodel_colour_span(
    cull: &mut crate::prepare::scene::world::WorldCull,
    start_surf: u16,
    surface_count: u16,
    already: &mut HashSet<u16>,
    baked_material_keys: &[Option<u64>],
    batch_primary_lights: &[u8],
) -> (u32, u32) {
    let mut added = 0u32;
    let mut refused = 0u32;
    let start = usize::from(start_surf);
    let end = start.saturating_add(usize::from(surface_count));
    for surf in start..end {
        let Ok(surf_u16) = u16::try_from(surf) else {
            continue;
        };
        if cull
            .draws
            .static_surfaces
            .get(surf)
            .copied()
            .unwrap_or(false)
            || !already.insert(surf_u16)
        {
            continue;
        }
        match packed_world_colour_key(cull, surf, baked_material_keys, batch_primary_lights) {
            Some(packed) => {
                cull.draws.items.push(WorldDrawItem {
                    key: packed,
                    surf: surf_u16,
                    run: 1,
                    kind: WorldDrawItemKind::BModel,
                    setup_key_changed: false,
                });
                added = added.saturating_add(1);
            }
            None => refused = refused.saturating_add(1),
        }
    }
    (added, refused)
}

pub(crate) fn refresh_draw_items_id(cull: &mut crate::prepare::scene::world::WorldCull) {
    let mut draw_items_id = cull.draws.static_id;
    let dynamic = &cull.draws.items[cull.draws.static_len..];
    if dynamic.is_empty() {
        cull.draws.content_id = draw_items_id;
        return;
    }
    crate::assemble::drawsurf::list::mix_content_id(&mut draw_items_id, dynamic.len() as u64);
    for item in dynamic {
        if item.kind == WorldDrawItemKind::BModel
            && let Some((model, pose)) =
                crate::assemble::drawsurf::retained_list::bmodel_owner_for_surf(
                    item.surf,
                    &cull.brush_models,
                    &cull.bmodel_world_from_local,
                )
        {
            crate::assemble::drawsurf::list::mix_content_id(&mut draw_items_id, u64::from(model));
            for word in pose.to_cols_array() {
                crate::assemble::drawsurf::list::mix_content_id(
                    &mut draw_items_id,
                    u64::from(word.to_bits()),
                );
            }
        }
        mix_draw_item(&mut draw_items_id, item);
    }
    cull.draws.content_id = draw_items_id;
}

fn mix_draw_item(draw_items_id: &mut u64, item: &WorldDrawItem) {
    crate::assemble::drawsurf::list::mix_content_id(draw_items_id, item.key);
    crate::assemble::drawsurf::list::mix_content_id(draw_items_id, u64::from(item.surf));
    crate::assemble::drawsurf::list::mix_content_id(draw_items_id, u64::from(item.run));
    crate::assemble::drawsurf::list::mix_content_id(
        draw_items_id,
        match item.kind {
            WorldDrawItemKind::Bsp(asset_world::CameraRangeKind::LitOpaque) => 0,
            WorldDrawItemKind::Bsp(asset_world::CameraRangeKind::LitTrans) => 1,
            WorldDrawItemKind::Bsp(asset_world::CameraRangeKind::Emissive) => 2,
            WorldDrawItemKind::BModel => 3,
            WorldDrawItemKind::Bsp(asset_world::CameraRangeKind::Decal) => 4,
        },
    );
    crate::assemble::drawsurf::list::mix_content_id(
        draw_items_id,
        u64::from(item.setup_key_changed),
    );
}
