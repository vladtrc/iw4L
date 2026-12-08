use super::{ArenaPack, ConstantBankIntern, MaterialGenerationId, PreparedExactDraw, TableEpoch};
use crate::contracts::native_camera::{FrameCamera, NativeFrameViews};
use dpvs_iw4::GfxDrawSurf;

use super::shadow_prepare::{ShadowLane, open_shadow_table_epoch, prepare_shadow_passes};
use super::{
    COLOUR_PREPARE_LANES, CameraPrepareState, ColourPlan, ColourPlanRowRef, ColourRowPlan,
    ExactColourBindingCache, ExactColourGeometry, ExactColourPipeline, ExactConstantArena,
    ExactFloatZResolve, ExactPipelineRegistry, ExactPrepare, ExactPrepareTarget,
    ExactShadowBindingCache, ExactTessBind, ExtractedColourRefs, ExtractedRenderFrameProducts,
    FrameProduct, FrameProductKind, FrameProductStatus, Mat4, MaterialDrawExecutor,
    MaterialExecView, MaterialRefusal, NativeDevice, NativeMsaa, NativeQueue, NativeView,
    PrepareTextureTables, PreparedColourRow, PublishedRenderFrame, RetainedDrawKind,
    RuntimeUploadedImageRegistry, SCENE_DEPTH_FORMAT, SamplerTable, SceneDepthTexture,
    SceneTextureState, SceneTextureTables, ShadowSubmitScratch, ShadowTextureTable,
    ShadowmapSpotArena, ShadowmapSpotGpu, ShadowmapSunArena, ShadowmapSunGpu, Vec3, Vec4,
    ViewTarget, as_u32, colour_plan_key, colour_row_at, exec_tables, floatz,
    is_viewmodel_colour_draw, plan_colour_draw, publish_this_frame_spot_shadow_views,
    publish_this_frame_sun_shadow_view, spot_rt_for_light, spot_shadow_view_missing,
    sun_shadow_view_missing, world_geometry_key,
};

fn run_colour_lanes(camera: CameraLane<'_>, shadow: ShadowLane<'_>) {
    let _prepare = perf::span!("colour_prepare", "iw4l.render");
    frame::workers::compute_pool().in_place_scope(|scope| {
        scope.spawn(move |_| prepare_shadow_passes(shadow));
        prepare_camera_colour(camera);
    });
}

#[expect(
    clippy::type_complexity,
    reason = "Explicit native GPU preparation inputs."
)]
pub(super) fn prepare_colour_lanes(
    views: &NativeFrameViews,
    frame: &PublishedRenderFrame,
    state: &mut super::ColourState,
    gpu: &crate::contracts::device::NativeGpuHandles,
    uploaded: &RuntimeUploadedImageRegistry,
) {
    let mut cameras = views.values().filter_map(camera_target_view);
    let view = cameras.next();
    let extra_views = cameras.count();
    run_colour_lanes(
        CameraLane {
            view,
            extra_views,
            frame,
            installed: &state.installed,
            geometry: &state.geometry,
            pipeline: &state.pipeline,
            registry: &state.registry,
            device: &gpu.device,
            queue: &gpu.queue,
            uploaded,
            binding_cache: &mut state.binding_cache,
            constant_arena: &mut state.constant_arena,
            scratch: &mut state.scratch,
            texture_table: &mut state.texture_table,
            cam: &mut state.cam,
        },
        ShadowLane {
            frame,
            installed_ready: state.installed.ready,
            geometry: &state.geometry,
            pipeline: &state.pipeline,
            registry: &state.registry,
            device: &gpu.device,
            queue: &gpu.queue,
            uploaded,
            binding_cache: &mut state.shadow_binding,
            shadow_table: &mut state.shadow_table,
            shadow_arena: &mut state.shadow_arena,
            spot_arena: &mut state.spot_arena,
            static_draws: &mut state.static_draws,
            shadowmap: &mut state.shadowmap,
            spotmap: &mut state.spotmap,
            scratch: &mut state.shadow_scratch,
        },
    );
}

pub(super) struct CameraLane<'a> {
    pub view: Option<CameraTargetView<'a>>,
    pub extra_views: usize,
    pub frame: &'a PublishedRenderFrame,
    pub installed: &'a InstalledColourPass,
    pub geometry: &'a ExactColourGeometry,
    pub pipeline: &'a ExactColourPipeline,
    pub registry: &'a ExactPipelineRegistry,
    pub device: &'a NativeDevice,
    pub queue: &'a NativeQueue,
    pub uploaded: &'a RuntimeUploadedImageRegistry,
    pub binding_cache: &'a mut ExactColourBindingCache,
    pub constant_arena: &'a mut ExactConstantArena,
    pub scratch: &'a mut ColourSubmitScratch,
    pub texture_table: &'a mut SceneTextureTables,
    pub cam: &'a mut CameraPrepareState,
}

pub(super) fn prepare_camera_colour(lane: CameraLane<'_>) {
    let CameraLane {
        view,
        extra_views,
        frame,
        installed,
        geometry,
        pipeline,
        registry,
        device,
        queue,
        uploaded,
        binding_cache,
        constant_arena,
        scratch,
        texture_table,
        cam,
    } = lane;
    let _span = perf::span!("prepare_camera", "iw4l.render");
    let extracted = ExtractedColourRefs::new(frame);
    let products = &extracted.frame.frame_products;
    *cam = CameraPrepareState::default();
    if !installed.ready {
        return;
    }
    let Some(sampler_table) = extracted.world.sampler_table.as_ref() else {
        return;
    };
    let sun_shadow_view_ready = installed.sun_shadow_view_ready;
    let colour = products.0.product(FrameProductKind::Colour);
    let light = products.0.product(FrameProductKind::Light);
    let emissive = products.0.product(FrameProductKind::Emissive);
    if colour.camera_draw_count() == 0
        && light.camera_draw_count() == 0
        && emissive.camera_draw_count() == 0
    {
        return;
    }

    let Some((target, _depth, _extracted_view, msaa)) = view else {
        return;
    };
    let extra = extra_views;
    if extra > 0 {
        return;
    }
    let samples = msaa.map_or(1, NativeMsaa::samples);
    let needs_floatz = installed.camera.needs_floatz;
    let needs_resolved_scene = installed.camera.needs_resolved_scene;

    let world_run_surfs = products.0.world_run_surfs.as_slice();
    let world_key = world_geometry_key(
        colour,
        light,
        emissive,
        geometry.static_identity.world_products,
        geometry.generation,
        products.0.world_run_revision,
    );
    let plan_key = colour_plan_key(
        colour,
        light,
        emissive,
        world_key,
        geometry.static_identity.smodel_index_count,
        geometry.xmodel.uploaded_topology,
        geometry.xmodel.index.len(),
        products.0.camera_lod.is_some(),
    );
    let mut colour_plan = scratch.colour_plan.take().unwrap_or_else(|| ColourPlan {
        key: plan_key,
        roots: Default::default(),
        resident_rows: Default::default(),
        resident_ranges: Default::default(),
        dynamic_rows: Vec::new(),
        order: Vec::new(),
        lane_ends: [0; COLOUR_PREPARE_LANES],
        resident_ends: None,
        static_lanes: [false; COLOUR_PREPARE_LANES],
    });
    let tables = [colour, light, emissive];
    let static_geometry = &extracted.world.static_geometry.smodel_draw_rows;
    let mut rebuilt = colour_plan.order.is_empty() || colour_plan.key != plan_key;
    // Root plans depend on installed static geometry, not dynamic topology or
    // the frame's changing list digest. Arc identity pins the source rows.
    let old = colour_plan.key;
    let static_geometry_changed = old.world.world_products != plan_key.world.world_products
        || old.world.geometry_generation != plan_key.world.geometry_generation
        || old.world.world_run_revision != plan_key.world.world_run_revision
        || old.smodel_index_count != plan_key.smodel_index_count
        || old.gpu_model_lod != plan_key.gpu_model_lod;
    for (product, table) in tables.iter().enumerate() {
        let root = table.camera_static.as_ref();
        let same_root = match (colour_plan.roots[product].as_ref(), root) {
            (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same_root && !static_geometry_changed {
            continue;
        }
        rebuilt = true;
        colour_plan.resident_ends = None;
        colour_plan.roots[product] = root.cloned();
        let rows = &mut colour_plan.resident_rows[product];
        let ranges = &mut colour_plan.resident_ranges[product];
        rows.clear();
        ranges.clear();
        if let Some(root) = root {
            for (id, item) in root.ordered_draws.iter().enumerate() {
                let start = rows.len();
                let tech = root
                    .draw_tech
                    .get(id)
                    .copied()
                    .unwrap_or(asset_material::runtime::TechType(0));
                plan_colour_draw(
                    product as u8,
                    id as u32,
                    item,
                    tech,
                    world_run_surfs,
                    &geometry.world_surface_ranges,
                    &geometry.smodel_surface_ranges,
                    &geometry.xmodel_surface_ranges,
                    rows,
                );
                ranges.push(start..rows.len());
            }
            if plan_key.gpu_model_lod {
                attach_variant_geometry(
                    rows,
                    colour,
                    light,
                    emissive,
                    &geometry.smodel_surface_ranges,
                    static_geometry,
                );
            }
        }
    }
    if rebuilt {
        colour_plan.key = plan_key;
        colour_plan.dynamic_rows.clear();
        colour_plan.order.clear();
        for (product, table) in tables.iter().enumerate() {
            for (id, item) in table.camera_rows() {
                let primary = GfxDrawSurf { packed: item.key }.primary_sort_key();
                if let Some(range) = colour_plan.resident_ranges[product].get(id) {
                    colour_plan
                        .order
                        .extend(range.clone().map(|index| ColourPlanRowRef {
                            product: product as u8,
                            resident: true,
                            index: index as u32,
                            primary,
                        }));
                } else {
                    let start = colour_plan.dynamic_rows.len();
                    let tech = table
                        .camera_row_at(id)
                        .and_then(|row| row.tech)
                        .unwrap_or(asset_material::runtime::TechType(0));
                    plan_colour_draw(
                        product as u8,
                        id as u32,
                        item,
                        tech,
                        world_run_surfs,
                        &geometry.world_surface_ranges,
                        &geometry.smodel_surface_ranges,
                        &geometry.xmodel_surface_ranges,
                        &mut colour_plan.dynamic_rows,
                    );
                    colour_plan
                        .order
                        .extend((start..colour_plan.dynamic_rows.len()).map(|index| {
                            ColourPlanRowRef {
                                product: product as u8,
                                resident: false,
                                index: index as u32,
                                primary,
                            }
                        }));
                }
            }
        }
        // Same stable primary-key order as the original whole-row sort,
        // but only compact references move, never static geometry descriptors.
        colour_plan.order.sort_by_key(|row| row.primary);
        if colour_plan.resident_ends.is_none() {
            for lane in &mut scratch.lanes {
                lane.held_shape = None;
            }
        }
        colour_plan.lane_ends =
            camera_lane_ends(&colour_plan.order, &mut colour_plan.resident_ends);
        let mut start = 0;
        colour_plan.static_lanes = colour_plan.lane_ends.map(|end| {
            let group = &colour_plan.order[start..end];
            start = end;
            !group.is_empty() && group.iter().all(|row| row.resident)
        });
        if plan_key.gpu_model_lod {
            attach_variant_geometry(
                &mut colour_plan.dynamic_rows,
                colour,
                light,
                emissive,
                &geometry.smodel_surface_ranges,
                static_geometry,
            );
        }
    }
    let exec_frame = &extracted.frame.exec_frame;
    let exec_view = exec_tables(extracted)
        .map(|(catalog, prepared)| MaterialExecView::camera(catalog, prepared, exec_frame));
    {
        let _owners = perf::span!("camera_owner_sources", "iw4l.render");
        scratch.static_owner_sources.fill(
            exec_view.filter(|_| exec_frame.portal.is_none()),
            colour,
            emissive,
        );
    }
    let prepare_target = ExactPrepareTarget {
        color: target.main_texture_format(),
        samples,
        depth: SCENE_DEPTH_FORMAT,
        forward_z: false,
    };
    let resident_epoch = ResidentCameraEpoch {
        roots: [colour.camera_static.clone(), emissive.camera_static.clone()],
        generation: geometry.generation,
        replaced_revision: uploaded.replaced_revision(),
        format: prepare_target.color,
        samples,
        sun_ready: sun_shadow_view_ready,
        base_shape: exec_frame
            .code_sources
            .live_constants()
            .map(|(i, rows)| (i, rows.len()))
            .collect(),
    };
    if scratch
        .resident_epoch
        .as_ref()
        .is_none_or(|held| !held.same(&resident_epoch))
    {
        for lane in &mut scratch.lanes {
            lane.held_shape = None;
            for (rows, root) in lane.resident_rows.iter_mut().zip(&resident_epoch.roots) {
                rows.clear();
                rows.resize_with(root.as_ref().map_or(0, |p| p.ordered_draws.len()), || None);
            }
        }
        scratch.resident_epoch = Some(resident_epoch);
    }
    // Existing slot words remain valid throughout this frame. Only new entries
    // need to touch the shared lock. Merge them back after all lanes join.
    let mut cached_textures = std::mem::take(&mut binding_cache.textures);
    let textures = std::sync::RwLock::new(SceneTextureState {
        slots: Default::default(),
        tables: std::mem::take(&mut texture_table.0),
    });
    let input = CameraRowsInput {
        extracted,
        products,
        colour,
        light,
        emissive,
        geometry,
        pipeline,
        registry,
        device,
        uploaded,
        sampler_table,
        textures: &textures,
        cached_textures: &cached_textures,
        exec_view,
        owner_sources: &scratch.static_owner_sources,
        plan: &colour_plan,
        prepare_target,
        glass_cull: view_cull_planes(exec_frame.clip_from_world),
        sun_shadow_view_ready,
    };
    let rows = colour_plan.order.as_slice();
    let lane_rows = |index: usize| {
        let start = index.checked_sub(1).map_or(0, |i| colour_plan.lane_ends[i]);
        &rows[start..colour_plan.lane_ends[index]]
    };
    let mut tallies: [Option<CameraRowTally>; COLOUR_PREPARE_LANES] = Default::default();
    frame::workers::compute_pool().in_place_scope(|scope| {
        let mut work = scratch.lanes.iter_mut().zip(tallies.iter_mut()).enumerate();
        let first = work.next();
        for (index, (lane, tally)) in work {
            let input = &input;
            let rows = lane_rows(index);
            scope.spawn(move |_| {
                *tally = Some(prepare_camera_rows(input, rows, lane, index as u8));
            });
        }
        if let Some((index, (lane, tally))) = first {
            let rows = lane_rows(index);
            *tally = Some(prepare_camera_rows(&input, rows, lane, index as u8));
        }
    });
    // Queue staging and buffer creation share backend locks. Publish only
    // after the parallel CPU preparation has joined, in lane order.
    for (lane, gpu) in scratch.lanes.iter_mut().zip(&mut constant_arena.gpu) {
        if lane.prepared.is_empty() && lane.viewmodel_prepared.is_empty() {
            continue;
        }
        let layout = lane
            .prepared
            .iter()
            .chain(&lane.viewmodel_prepared)
            .find_map(|draw| {
                pipeline
                    .get(draw.port)
                    .map(|_| &super::shared_material_layouts()[0])
            });
        lane.arena_pack.upload(
            gpu,
            layout,
            registry,
            device,
            queue,
            "iw4_exact_vs_constant_arena",
        );
    }
    let textures = textures
        .into_inner()
        .expect("scene texture tables are never poisoned");
    for (cached, added) in cached_textures.iter_mut().zip(textures.slots) {
        cached.extend(added);
    }
    binding_cache.textures = cached_textures;
    texture_table.0 = textures.tables;

    // Draw order is row order only while lanes take contiguous shares and are
    // concatenated in lane order.
    let mut tally = CameraRowTally::default();
    for lane_tally in tallies.into_iter().flatten() {
        tally.absorb(lane_tally);
    }
    let mut prepared = std::mem::take(&mut scratch.next_prepared);
    let mut viewmodel_prepared = std::mem::take(&mut scratch.viewmodel_prepared);
    prepared.clear();
    viewmodel_prepared.clear();
    for lane in &mut scratch.lanes {
        if lane.held_shape.is_some() {
            prepared.extend_from_slice(&lane.prepared);
        } else {
            prepared.append(&mut lane.prepared);
        }
        viewmodel_prepared.append(&mut lane.viewmodel_prepared);
    }
    let CameraRowTally {
        ready_draws,
        refused_draws,
    } = tally;
    // Viewmodel rows are last for depth-hack order, never held behind a
    // separate pipeline retry gate.
    prepared.append(&mut viewmodel_prepared);

    cam.active = true;
    cam.needs_floatz = needs_floatz;
    cam.needs_resolved_scene = needs_resolved_scene;
    cam.ready_draws = ready_draws;
    cam.refused_draws = refused_draws;
    cam.pipeline_not_ready = 0;
    super::coalesce_exact_draws(&mut prepared);
    let unchanged = exec_frame.portal.is_none()
        && prepared.len() == scratch.prepared.len()
        && prepared
            .iter()
            .zip(&scratch.prepared)
            .all(|(a, b)| a.same_submission(b));
    if !unchanged {
        // Save the ordered cull-table edits while both command lists are available.
        // A consumer that skipped this revision must republish its whole table.
        scratch.bounds_delta_from = Some(scratch.prepared_revision);
        scratch.changed_bounds.clear();
        scratch
            .changed_bounds
            .extend(prepared.iter().enumerate().filter_map(|(i, next)| {
                scratch
                    .prepared
                    .get(i)
                    .is_none_or(|old| !next.same_cull_geometry(old))
                    .then_some(i)
            }));
        std::mem::swap(&mut prepared, &mut scratch.prepared);
        scratch.prepared_revision = scratch.prepared_revision.wrapping_add(1);
    }
    prepared.clear();
    scratch.next_prepared = prepared;
    scratch.viewmodel_prepared = viewmodel_prepared;
    scratch.colour_plan = Some(colour_plan);
}

#[derive(Default)]
pub(super) struct InstalledColourPass {
    ready: bool,
    sun_shadow_view_ready: bool,
    camera: CameraFrameTargets,
}

#[derive(Clone, Copy, Default)]
struct CameraFrameTargets {
    needs_floatz: bool,
    needs_resolved_scene: bool,
}

pub(super) struct SharedColourSetup<'w> {
    pipeline: &'w ExactColourPipeline,
    constant_arena: &'w mut ExactConstantArena,
    shadow_arena: &'w mut ShadowmapSunArena,
    spot_arena: &'w mut ShadowmapSpotArena,
    shadowmap: &'w mut ShadowmapSunGpu,
    spotmap: &'w mut ShadowmapSpotGpu,
}

impl SharedColourSetup<'_> {
    fn install(
        &mut self,
        extracted: ExtractedColourRefs<'_>,
        device: &NativeDevice,
        uploaded: &mut RuntimeUploadedImageRegistry,
    ) -> Option<SharedColourResources> {
        let products = &extracted.frame.frame_products;
        install_shared_colour_resources(SharedColourInstall {
            products,
            extracted,
            pipeline: &self.pipeline,
            device,
            uploaded,
            constant_arena: &mut self.constant_arena,
            shadow_arena: &mut self.shadow_arena,
            spot_arena: &mut self.spot_arena,
            shadowmap: &mut self.shadowmap,
            spotmap: &mut self.spotmap,
        })
    }
}

pub(super) struct CameraTargetSetup<'w> {
    dof: &'w super::super::postfx::ExtractedPostFx,
    floatz: &'w mut ExactFloatZResolve,
    resolved_scene: &'w mut super::super::resolved_scene::ResolvedScene,
}

impl CameraTargetSetup<'_> {
    fn install(
        &mut self,
        views: &NativeFrameViews,
        extracted: ExtractedColourRefs<'_>,
        device: &NativeDevice,
        uploaded: &mut RuntimeUploadedImageRegistry,
    ) -> CameraFrameTargets {
        let mut cameras = views.values().filter_map(camera_target_view);
        let camera_view = match (cameras.next(), cameras.count()) {
            (view, 0) => view,
            _ => None,
        };
        install_camera_frame_targets(CameraTargetInstall {
            view: camera_view,
            extracted,
            dof: &self.dof,
            device,
            uploaded,
            floatz: &mut self.floatz,
            resolved_scene: &mut self.resolved_scene,
        })
    }
}

pub(super) struct ColourBindingEpochs<'w> {
    binding_cache: &'w mut ExactColourBindingCache,
    texture_table: &'w mut SceneTextureTables,
    scratch: &'w mut ColourSubmitScratch,
    shadow_binding: &'w mut ExactShadowBindingCache,
    shadow_table: &'w mut ShadowTextureTable,
    shadow_scratch: &'w mut ShadowSubmitScratch,
}

impl ColourBindingEpochs<'_> {
    fn open(&mut self, uploaded: &RuntimeUploadedImageRegistry, generation: MaterialGenerationId) {
        open_scene_table_epoch(
            &mut self.binding_cache,
            &mut self.texture_table,
            &mut self.scratch,
            uploaded,
            generation,
        );
        open_shadow_table_epoch(
            &mut self.shadow_binding,
            &mut self.shadow_table,
            &mut self.shadow_scratch,
            uploaded,
            generation,
        );
    }
}

pub(super) fn install_shared_colour_pass(
    views: &NativeFrameViews,
    frame: &PublishedRenderFrame,
    device: &NativeDevice,
    uploaded: &mut RuntimeUploadedImageRegistry,
    state: &mut super::ColourState,
    dof: &super::super::postfx::ExtractedPostFx,
    floatz: &mut ExactFloatZResolve,
) {
    state.installed = InstalledColourPass::default();
    let extracted = ExtractedColourRefs::new(frame);
    let mut shared_setup = SharedColourSetup {
        pipeline: &state.pipeline,
        constant_arena: &mut state.constant_arena,
        shadow_arena: &mut state.shadow_arena,
        spot_arena: &mut state.spot_arena,
        shadowmap: &mut state.shadowmap,
        spotmap: &mut state.spotmap,
    };
    let Some(shared) = shared_setup.install(extracted, device, uploaded) else {
        return;
    };
    let mut camera_setup = CameraTargetSetup {
        dof,
        floatz,
        resolved_scene: &mut state.resolved_scene,
    };
    let camera = camera_setup.install(views, extracted, device, uploaded);
    let generation = extracted.world.generation;
    let mut epochs = ColourBindingEpochs {
        binding_cache: &mut state.binding_cache,
        texture_table: &mut state.texture_table,
        scratch: &mut state.scratch,
        shadow_binding: &mut state.shadow_binding,
        shadow_table: &mut state.shadow_table,
        shadow_scratch: &mut state.shadow_scratch,
    };
    epochs.open(uploaded, generation);
    state.installed = InstalledColourPass {
        ready: true,
        sun_shadow_view_ready: shared.sun_shadow_view_ready,
        camera,
    };
}

type CameraTargetView<'a> = (
    &'a ViewTarget,
    &'a SceneDepthTexture,
    &'a NativeView,
    Option<&'a NativeMsaa>,
);

fn camera_target_view(view: &FrameCamera) -> Option<CameraTargetView<'_>> {
    view.scene.as_ref()?;
    Some((
        view.target.as_ref()?,
        view.depth.as_ref()?,
        &view.view,
        Some(&view.msaa),
    ))
}

struct CameraTargetInstall<'a, 'r> {
    view: Option<CameraTargetView<'a>>,
    extracted: ExtractedColourRefs<'r>,
    dof: &'a super::super::postfx::ExtractedPostFx,
    device: &'a NativeDevice,
    uploaded: &'a mut RuntimeUploadedImageRegistry,
    floatz: &'a mut ExactFloatZResolve,
    resolved_scene: &'a mut super::super::resolved_scene::ResolvedScene,
}

fn install_camera_frame_targets(install: CameraTargetInstall<'_, '_>) -> CameraFrameTargets {
    let extracted = install.extracted;
    let products = &extracted.frame.frame_products;
    let colour = products.0.product(FrameProductKind::Colour);
    let light = products.0.product(FrameProductKind::Light);
    let emissive = products.0.product(FrameProductKind::Emissive);
    if colour.camera_draw_count() == 0
        && light.camera_draw_count() == 0
        && emissive.camera_draw_count() == 0
    {
        return CameraFrameTargets::default();
    }
    let Some((target, depth, _extracted_view, msaa)) = install.view else {
        return CameraFrameTargets::default();
    };
    let samples = msaa.map_or(1, NativeMsaa::samples);

    install.floatz.resolved_frame = None;
    let needs_floatz = install.dof.frame.dof.active()
        || colour.has_codemesh
        || light.has_codemesh
        || emissive.has_codemesh
        || colour.binds_code_texture(super::CODE_TEXTURE_FLOATZ)
        || light.binds_code_texture(super::CODE_TEXTURE_FLOATZ)
        || emissive.binds_code_texture(super::CODE_TEXTURE_FLOATZ);
    let distortion = products.0.product(FrameProductKind::Distortion);
    let needs_resolved_scene =
        (matches!(distortion.status, FrameProductStatus::ResolveReady { .. })
            && !distortion.ordered_draws.is_empty())
            || colour.binds_code_texture(super::CODE_TEXTURE_RESOLVED_POST_SUN)
            || light.binds_code_texture(super::CODE_TEXTURE_RESOLVED_POST_SUN)
            || emissive.binds_code_texture(super::CODE_TEXTURE_RESOLVED_POST_SUN);
    if needs_resolved_scene {
        let (view, _resized) = install
            .resolved_scene
            .ensure(install.device.wgpu_device(), target.main_texture());
        install
            .uploaded
            .publish_frame_target(|registry| &mut registry.resolved_post_sun, Some(view));
    }
    let size = depth.texture.size();
    let view = floatz::ensure_target(
        install.floatz,
        install.device.wgpu_device(),
        size.width,
        size.height,
        samples,
    );
    if needs_floatz {
        install
            .uploaded
            .publish_frame_target(|registry| &mut registry.float_z, view);
        floatz::prepare_blit(install.floatz, install.device.wgpu_device());
    } else {
        floatz::forget_blit(install.floatz);
    }

    CameraFrameTargets {
        needs_floatz,
        needs_resolved_scene,
    }
}

struct SharedColourInstall<'a, 'r> {
    products: &'r ExtractedRenderFrameProducts,
    extracted: ExtractedColourRefs<'r>,
    pipeline: &'r ExactColourPipeline,
    device: &'r NativeDevice,
    uploaded: &'a mut RuntimeUploadedImageRegistry,
    constant_arena: &'a mut ExactConstantArena,
    shadow_arena: &'a mut ShadowmapSunArena,
    spot_arena: &'a mut ShadowmapSpotArena,
    shadowmap: &'a mut ShadowmapSunGpu,
    spotmap: &'a mut ShadowmapSpotGpu,
}

#[derive(Clone, Copy)]
struct SharedColourResources {
    sun_shadow_view_ready: bool,
}

fn install_shared_colour_resources(
    install: SharedColourInstall<'_, '_>,
) -> Option<SharedColourResources> {
    let generation = install.extracted.world.generation;
    if install.constant_arena.generation != generation {
        install.constant_arena.generation = generation;
        for gpu in &mut install.constant_arena.gpu {
            *gpu = Default::default();
        }
    }
    if install.pipeline.ports.is_empty() {
        return None;
    }
    let _sampler_table = install.extracted.world.sampler_table.as_ref()?;
    install.shadow_arena.open_generation(generation);
    install.spot_arena.open_generation(generation);
    let sun_shadow_view_ready = publish_this_frame_sun_shadow_view(
        install.products,
        install.uploaded,
        install.shadowmap,
        install.device,
    );
    let _spot_shadow_view_ready = publish_this_frame_spot_shadow_views(
        install.products,
        install.uploaded,
        install.spotmap,
        install.device,
    );
    Some(SharedColourResources {
        sun_shadow_view_ready,
    })
}

fn view_cull_planes(clip_from_world: Option<Mat4>) -> Option<[Vec4; 5]> {
    let m = clip_from_world?;
    let (x, y, w) = (m.row(0), m.row(1), m.row(3));
    let mut planes = [w + x, w - x, w + y, w - y, w];
    for plane in &mut planes {
        let len = plane.truncate().length();
        if !len.is_finite() || len <= f32::EPSILON {
            return None;
        }
        *plane /= len;
    }
    Some(planes)
}

fn sphere_outside(planes: &[Vec4; 5], centre: Vec3, radius: f32) -> bool {
    planes
        .iter()
        .any(|plane| plane.truncate().dot(centre) + plane.w < -radius)
}

#[derive(Default)]
struct StaticCameraSources {
    lanes: [Vec<super::super::backend::material_exec::StaticOwnerSources>; 2],
    active: bool,
    shape_revision: u64,
}

impl StaticCameraSources {
    fn fill(
        &mut self,
        view: Option<MaterialExecView<'_>>,
        colour: &FrameProduct,
        emissive: &FrameProduct,
    ) {
        let Some(view) = view else {
            self.active = false;
            return;
        };
        self.active = true;
        let changed = std::sync::atomic::AtomicBool::new(false);
        frame::workers::compute_pool().in_place_scope(|scope| {
            for (lane, root) in self.lanes.iter_mut().zip([
                colour.camera_static.as_ref(),
                emissive.camera_static.as_ref(),
            ]) {
                let Some(root) = root else {
                    if !lane.is_empty() {
                        changed.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    lane.clear();
                    continue;
                };
                if lane.len() != root.camera_code_owners.len() {
                    changed.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                lane.resize_with(root.camera_code_owners.len(), Default::default);
                let changed = &changed;
                for (sources, owners) in lane
                    .chunks_mut(128)
                    .zip(root.camera_code_owners.chunks(128))
                {
                    scope.spawn(move |_| {
                        for (source, owner) in sources.iter_mut().zip(owners) {
                            let item = &root.ordered_draws[owner.representative as usize];
                            if source.fill(view, item, owner.constant_mask) {
                                changed.store(true, std::sync::atomic::Ordering::Relaxed);
                            }
                        }
                    });
                }
            }
        });
        if changed.load(std::sync::atomic::Ordering::Relaxed) {
            self.shape_revision = self.shape_revision.wrapping_add(1);
        }
    }

    fn canonical_source(
        &self,
        mut key: super::constant_patch::ConstantSourceKey,
    ) -> super::constant_patch::ConstantSourceKey {
        if self
            .owner_by_id(key.owner)
            .is_some_and(|owner| !owner.has_overlay(key.index))
        {
            key.owner = u64::MAX;
        }
        key
    }

    fn owner_by_id(
        &self,
        owner: u64,
    ) -> Option<&super::super::backend::material_exec::StaticOwnerSources> {
        let domain = (owner >> 32) as u32;
        let kind = if domain == FrameProductKind::Colour as u32 {
            FrameProductKind::Colour
        } else if domain == FrameProductKind::Emissive as u32 {
            FrameProductKind::Emissive
        } else {
            return None;
        };
        self.get(kind, owner as u32)
    }

    fn constant_word(
        &self,
        key: super::constant_patch::ConstantSourceKey,
        base: &asset_material::runtime::RuntimeCodeSources,
    ) -> Option<[u32; 4]> {
        if key.owner == u64::MAX {
            return base.constant_word(key.index, key.row);
        }
        self.owner_by_id(key.owner)?
            .constant_word(base, key.index, key.row)
    }

    fn get(
        &self,
        kind: FrameProductKind,
        owner: u32,
    ) -> Option<&super::super::backend::material_exec::StaticOwnerSources> {
        if !self.active {
            return None;
        }
        let lane = match kind {
            FrameProductKind::Colour => 0,
            FrameProductKind::Emissive => 1,
            _ => return None,
        };
        self.lanes[lane].get(owner as usize)
    }
}

struct CameraRowsInput<'a> {
    extracted: ExtractedColourRefs<'a>,
    products: &'a ExtractedRenderFrameProducts,
    colour: &'a FrameProduct,
    light: &'a FrameProduct,
    emissive: &'a FrameProduct,
    geometry: &'a ExactColourGeometry,
    pipeline: &'a ExactColourPipeline,
    registry: &'a ExactPipelineRegistry,
    device: &'a NativeDevice,
    uploaded: &'a RuntimeUploadedImageRegistry,
    sampler_table: &'a SamplerTable,
    textures: &'a std::sync::RwLock<SceneTextureState>,
    cached_textures: &'a super::ColourBindingLanes,
    exec_view: Option<MaterialExecView<'a>>,
    owner_sources: &'a StaticCameraSources,
    plan: &'a ColourPlan,
    prepare_target: ExactPrepareTarget,
    glass_cull: Option<[Vec4; 5]>,
    sun_shadow_view_ready: bool,
}

/// Keep the initial balanced assignment of resident commands for the lifetime
/// of the geometry plan. Dynamic rows can move the cuts within the gaps.
fn camera_lane_ends(
    rows: &[ColourPlanRowRef],
    resident_ends: &mut Option<[usize; COLOUR_PREPARE_LANES]>,
) -> [usize; COLOUR_PREPARE_LANES] {
    let share = rows.len().div_ceil(COLOUR_PREPARE_LANES);
    let mut ends = std::array::from_fn(|i| ((i + 1) * share).min(rows.len()));
    if let Some(quotas) = resident_ends {
        let mut positions = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.resident)
            .map(|(i, _)| i)
            .peekable();
        let mut consumed = 0;
        let mut lo = 0;
        for (end, &quota) in ends.iter_mut().zip(quotas.iter()) {
            while consumed < quota {
                lo = positions
                    .next()
                    .expect("resident rows belong to the installed root")
                    + 1;
                consumed += 1;
            }
            *end = (*end).clamp(lo, positions.peek().copied().unwrap_or(rows.len()));
        }
    } else {
        let mut start = 0;
        let mut count = 0;
        *resident_ends = Some(ends.map(|end| {
            count += rows[start..end].iter().filter(|row| row.resident).count();
            start = end;
            count
        }));
    }
    ends
}

#[derive(Default)]
struct CameraRowTally {
    ready_draws: u32,
    refused_draws: u32,
}

impl CameraRowTally {
    fn absorb(&mut self, next: Self) {
        self.ready_draws = self.ready_draws.saturating_add(next.ready_draws);
        self.refused_draws = self.refused_draws.saturating_add(next.refused_draws);
    }
}

/// Resolve immutable authored variant indices into the installed geometry.
/// The frontend has already compacted the ordered owner/material domain.
fn attach_variant_geometry(
    rows: &mut [ColourRowPlan],
    colour: &FrameProduct,
    light: &FrameProduct,
    emissive: &FrameProduct,
    ranges: &[(u32, u32)],
    geometry: &[asset_world::StaticDrawRow],
) {
    for row in rows {
        let Some(item) = colour_row_at(
            colour,
            light,
            emissive,
            row.product,
            row.draw_index as usize,
        )
        .map(|row| row.item) else {
            continue;
        };
        let RetainedDrawKind::Smodel {
            lod_surfaces: Some(surfaces),
            world_from_local,
            ..
        } = item.kind
        else {
            continue;
        };
        let mut union: Option<([f32; 3], [f32; 3])> = None;
        let mut complete_bounds = true;
        let variants = surfaces.map(|surface| {
            let Some(&(start, count)) =
                ranges.get(surface as usize).filter(|(_, count)| *count > 0)
            else {
                return super::CameraLodVariant::default();
            };
            let bounds = geometry
                .get(surface as usize)
                .and_then(asset_world::StaticDrawRow::bounds)
                .map(|(lo, hi)| super::transform_aabb(lo, hi, world_from_local));
            if let Some((lo, hi)) = bounds {
                union = Some(match union {
                    None => (lo, hi),
                    Some((a, b)) => (
                        std::array::from_fn(|i| a[i].min(lo[i])),
                        std::array::from_fn(|i| b[i].max(hi[i])),
                    ),
                });
            } else {
                complete_bounds = false;
            }
            super::CameraLodVariant {
                start,
                count,
                bounds,
            }
        });
        row.rigid_variants = Some(std::sync::Arc::new(variants));
        row.rigid_bounds = if complete_bounds { union } else { None };
    }
}

fn prepare_camera_rows(
    input: &CameraRowsInput<'_>,
    rows: &[ColourPlanRowRef],
    lane: &mut ColourPrepareLane,
    lane_index: u8,
) -> CameraRowTally {
    let CameraRowsInput {
        extracted,
        products,
        colour,
        light,
        emissive,
        geometry,
        pipeline,
        registry,
        device,
        uploaded,
        sampler_table,
        textures,
        cached_textures,
        exec_view,
        owner_sources,
        plan,
        prepare_target,
        glass_cull,
        sun_shadow_view_ready,
    } = *input;
    let static_lane = plan.static_lanes[usize::from(lane_index)] && owner_sources.active;
    if static_lane
        && lane.held_shape == Some(owner_sources.shape_revision)
        && lane
            .texture_guards
            .iter()
            .all(|&(owner, index, state, image)| {
                owner_sources.owner_by_id(owner).and_then(|sources| {
                    sources.texture_word(&extracted.frame.exec_frame.code_sources, index)
                }) == Some((state, image))
            })
    {
        // This lane owns its entire arena. With identical resident membership,
        // addresses and patch destinations remain live until normal admission resumes.
        lane.arena_pack.update_patch_values(|key| {
            owner_sources.constant_word(key, &extracted.frame.exec_frame.code_sources)
        });
        return CameraRowTally {
            ready_draws: as_u32(rows.len()),
            refused_draws: 0,
        };
    }
    lane.held_shape = None;
    lane.texture_guards.clear();
    let mut static_hits = 0;
    let exit_discard = extracted.frame.exec_frame.portal.is_some()
        && super::portal_scene::exit_clip_mode(device.wgpu_device())
            == d3d9_sm3::ExitClipMode::FragmentDiscard;
    let mut ready_draws = 0u32;
    let mut refused_draws = 0u32;
    let mut prepared = std::mem::take(&mut lane.prepared);
    let mut viewmodel_prepared = std::mem::take(&mut lane.viewmodel_prepared);
    prepared.clear();
    viewmodel_prepared.clear();
    lane.arena_pack.begin_list();
    let mut executor = std::mem::take(&mut lane.executor);
    executor.begin_list();
    let bank_intern = std::mem::take(&mut lane.bank_intern);
    for slots in &mut lane.texture_hits {
        slots.clear();
    }
    let mut exact_prepare = ExactPrepare {
        portal_view: None,
        slice_plane: None,
        instance: 0,
        resident_constant_owner: None,
        slice_groups: Default::default(),
        extracted,
        geometry,
        pipeline_res: pipeline,
        registry,
        device,
        uploaded,
        spot_shadow_select: None,
        sampler_table,
        textures: PrepareTextureTables::SceneShared {
            shared: textures,
            cached: cached_textures,
            local: &mut lane.texture_hits,
        },
        arena: Some(&mut lane.arena_pack),
        bank_intern,
    };
    exact_prepare.bank_intern.begin_pack_intern_frame();
    for &id in rows {
        let planned = plan.row(id);
        let Some(row) = colour_row_at(
            colour,
            light,
            emissive,
            planned.product,
            planned.draw_index as usize,
        ) else {
            continue;
        };
        let live = row.item;
        let admitted_tech = row.tech;
        let admitted_material = row.material;
        let static_row = row
            .static_row
            .filter(|_| planned.world_surface_override.is_none())
            .and_then(|(kind, id)| {
                let domain = match kind {
                    FrameProductKind::Colour => 0,
                    FrameProductKind::Emissive => 1,
                    _ => return None,
                };
                Some((domain, id as usize))
            });
        let static_owner = row
            .code_owner
            .and_then(|(kind, owner)| owner_sources.get(kind, owner));
        exact_prepare.resident_constant_owner = row
            .code_owner
            .filter(|_| static_owner.is_some())
            .map(|(kind, id)| (u64::from(kind as u32) << 32) | u64::from(id));
        if let RetainedDrawKind::Glass { draw, .. } = live.kind
            && let Some(planes) = glass_cull.as_ref()
            && let Some(&[x, y, z, radius]) = extracted.frame.glass_mesh_bounds.get(draw as usize)
            && sphere_outside(planes, Vec3::new(x, y, z), radius)
        {
            continue;
        }
        let tech = admitted_tech.unwrap_or(planned.technique);
        let row = PreparedColourRow {
            item: live,
            world_surf: planned.world_surface_override,
        };
        let expanded;
        let item = match row.expanded_item() {
            Some(owned) => {
                expanded = owned;
                &expanded
            }
            None => live,
        };
        let index_span = planned.index_span;
        if let (Some(key), Some(owner)) = (static_row, static_owner)
            && let Some(template) = lane.resident_rows[key.0]
                .get(key.1)
                .and_then(Option::as_deref)
            && template.tech == tech
            && owner.shape_revision() == Some(template.owner_shape)
            && template.textures.iter().all(|guard| {
                owner.texture_word(&extracted.frame.exec_frame.code_sources, guard.0)
                    == Some((guard.1, guard.2))
            })
        {
            let start = prepared.len();
            let mut valid = true;
            for held in &template.draws {
                let Some(base) = held
                    .resident_constant
                    .and_then(|handle| exact_prepare.arena.as_deref_mut()?.hold_resident(handle))
                else {
                    valid = false;
                    break;
                };
                let mut draw = held.clone();
                draw.constant_base = Some(base);
                prepared.push(draw);
            }
            if valid {
                if static_lane
                    && matches!(
                        live.kind,
                        RetainedDrawKind::World { .. } | RetainedDrawKind::Smodel { .. }
                    )
                {
                    let owner_id = exact_prepare
                        .resident_constant_owner
                        .expect("resident row has an owner");
                    lane.texture_guards.extend(
                        template
                            .textures
                            .iter()
                            .map(|&(i, state, image)| (owner_id, i, state, image)),
                    );
                    static_hits += 1;
                }
                ready_draws = ready_draws.saturating_add(1);
                continue;
            }
            prepared.truncate(start);
        }
        let mut instances = [None, None];
        if !is_viewmodel_colour_draw(&item.kind, item.key)
            && let Some(portal) = extracted.frame.exec_frame.portal.as_ref()
            && matches!(item.kind, RetainedDrawKind::XModel { .. })
        {
            for (instance, placement) in portal.entity_instances(&item.kind).into_iter().enumerate()
            {
                let mut copy = *item;
                placement.apply_to(&mut copy.kind);
                instances[instance] = Some((copy, placement.slice_plane));
            }
        }
        for (instance, placement) in instances.iter().enumerate() {
            let (item, slice_plane) = match placement {
                Some((placed, plane)) => (placed, *plane),
                None if instance == 0 => (item, None),
                None => continue,
            };
            exact_prepare.instance = instance as u16;
            exact_prepare.slice_plane = slice_plane;
            let mut source_cache = None;
            for portal_tag in super::portal_draw_tags(
                &extracted.frame.exec_frame,
                &item.kind,
                &products.0.world_run_surfs,
                item.key,
            ) {
                let foreign_world =
                    extracted
                        .frame
                        .exec_frame
                        .portal
                        .as_ref()
                        .is_some_and(|portal| {
                            portal_tag
                                .checked_sub(1)
                                .and_then(|view| portal.worlds.get(view as usize))
                                .copied()
                                .is_some_and(|world| world != portal.camera_world)
                        });
                let tech = if foreign_world {
                    asset_material::runtime::TechType(lighting_iw4::without_sun_shadow(tech.0))
                } else {
                    tech
                };
                exact_prepare.portal_view = Some(portal_tag);
                if exit_discard
                    && super::portal_scene::exit_class(extracted, portal_tag, &item.kind)
                        == super::portal_scene::ExitClass::Outside
                {
                    continue;
                }
                let mut sky_item;
                let item = if matches!(
                    item.kind,
                    RetainedDrawKind::XModel {
                        object_id: u16::MAX,
                        ..
                    }
                ) && let Some(view) = exec_view
                {
                    sky_item = *item;
                    if let RetainedDrawKind::XModel {
                        ref mut world_from_local,
                        ..
                    } = sky_item.kind
                    {
                        // Only the sky centre follows the unfolded camera.
                        world_from_local.w_axis = view.in_world(portal_tag).view_origin.extend(1.0);
                    }
                    &sky_item
                } else {
                    item
                };
                let executed = exec_view.map_or(
                    Err(MaterialRefusal::StaleMaterialGeneration {
                        retained: colour.generation_id,
                        current: extracted.world.generation,
                    }),
                    |view| {
                        let view = view.in_world(portal_tag);

                        let admitted = (admitted_tech == Some(tech))
                            .then_some(admitted_material)
                            .flatten();
                        let owner = (admitted_tech == Some(tech))
                            .then_some(static_owner)
                            .flatten();
                        executor.execute_admitted(view, item, tech, admitted, owner)
                    },
                );
                let execution = match executed {
                    Ok(()) => executor.execution(),
                    Err(ref cause) => {
                        if matches!(
                            item.kind,
                            RetainedDrawKind::XModel {
                                object_id: u16::MAX,
                                ..
                            }
                        ) {
                            diag::warn_once!(
                                World,
                                "sky draw execution refused: tag={portal_tag} key={} cause={cause:?}",
                                item.key
                            );
                        }
                        continue;
                    }
                };
                let viewmodel = is_viewmodel_colour_draw(&item.kind, item.key);
                let dependencies = super::ShadowProductDependencies::from_execution(execution);
                let spot_select = if dependencies.spot {
                    let light = GfxDrawSurf { packed: item.key }.scene_light_index();
                    spot_rt_for_light(products, light)
                } else {
                    None
                };
                exact_prepare.spot_shadow_select = spot_select;
                if sun_shadow_view_missing(sun_shadow_view_ready, dependencies.sun) {
                    refused_draws = refused_draws.saturating_add(1);
                    continue;
                }
                if spot_shadow_view_missing(uploaded, dependencies.spot, spot_select) {
                    refused_draws = refused_draws.saturating_add(1);
                    continue;
                }
                let dest = if viewmodel {
                    &mut viewmodel_prepared
                } else {
                    &mut prepared
                };
                let dest_start = dest.len();
                // Sky follows the unfolded camera; other instances keep one
                // physical source for every view that draws them this frame.
                if matches!(
                    item.kind,
                    RetainedDrawKind::XModel {
                        object_id: u16::MAX,
                        ..
                    }
                ) {
                    source_cache = None;
                }
                match exact_prepare.prepare_ready_hit(
                    item,
                    &executor,
                    prepare_target,
                    &mut source_cache,
                    dependencies,
                    dest,
                ) {
                    Ok(_) => {
                        if let Some((start, count)) = index_span {
                            let mut span_ok = true;
                            for draw in &mut dest[dest_start..] {
                                if matches!(draw.tess, ExactTessBind::World) {
                                    let logical_len =
                                        as_u32(geometry.static_identity.world_index_count);
                                    if start.saturating_add(count) > logical_len {
                                        span_ok = false;
                                        break;
                                    }
                                    draw.start = start;
                                    draw.count = count;
                                } else if matches!(
                                    draw.tess,
                                    ExactTessBind::Smodel | ExactTessBind::XModel
                                ) {
                                    draw.start = start;
                                    draw.count = count;
                                }
                            }
                            if !span_ok {
                                dest.truncate(dest_start);
                                refused_draws = refused_draws.saturating_add(1);
                                continue;
                            }
                        }
                        if let Some(variants) = &planned.rigid_variants {
                            for draw in &mut dest[dest_start..] {
                                draw.camera_lod_variants = Some(std::sync::Arc::clone(variants));
                                draw.cull_bounds = planned.rigid_bounds;
                            }
                        }
                        if let (Some(key), Some(owner_shape)) = (
                            static_row,
                            static_owner.and_then(|owner| owner.shape_revision()),
                        ) && !viewmodel
                            && !dependencies.spot
                            && dest.len() > dest_start
                            && dest[dest_start..]
                                .iter()
                                .all(|draw| draw.resident_constant.is_some())
                        {
                            let mut textures: Vec<_> = execution
                                .iter_passes()
                                .flat_map(|pass| {
                                    pass.code_samplers
                                        .iter()
                                        .map(|lane| (lane.index, lane.sampler_state, lane.image))
                                })
                                .collect();
                            textures.sort_by_key(|row| row.0);
                            textures.dedup();
                            lane.resident_rows[key.0][key.1] = Some(Box::new(ResidentCameraRow {
                                tech,
                                owner_shape,
                                textures,
                                draws: dest[dest_start..].to_vec(),
                            }));
                        }
                        ready_draws = ready_draws.saturating_add(1);
                    }
                    Err(cause) => {
                        if matches!(
                            item.kind,
                            RetainedDrawKind::XModel {
                                object_id: u16::MAX,
                                ..
                            }
                        ) {
                            diag::warn_once!(
                                World,
                                "sky draw submit refused: tag={portal_tag} key={} cause={cause:?}",
                                item.key
                            );
                        }
                        refused_draws = refused_draws.saturating_add(1);
                    }
                }
            }
        }
    }
    exact_prepare.bank_intern.sweep_pack_intern();
    lane.bank_intern = std::mem::take(&mut exact_prepare.bank_intern);
    drop(exact_prepare);
    lane.executor = executor;
    {
        let _patch = perf::span!("camera_constant_program", "iw4l.render");
        lane.arena_pack.prepare_constant_patches(
            owner_sources.shape_revision,
            |key| owner_sources.canonical_source(key),
            |key| owner_sources.constant_word(key, &extracted.frame.exec_frame.code_sources),
        );
    }

    for draw in prepared.iter_mut().chain(&mut viewmodel_prepared) {
        draw.arena_lane = lane_index;
    }
    if static_lane && static_hits == rows.len() {
        lane.texture_guards
            .sort_unstable_by_key(|&(owner, i, state, image)| {
                (owner, i, state, image.map(|id| id.0))
            });
        lane.texture_guards.dedup();
        lane.held_shape = Some(owner_sources.shape_revision);
    }
    lane.prepared = prepared;
    lane.viewmodel_prepared = viewmodel_prepared;
    CameraRowTally {
        ready_draws,
        refused_draws,
    }
}

fn open_scene_table_epoch(
    binding_cache: &mut ExactColourBindingCache,
    scene_tables: &mut SceneTextureTables,
    scratch: &mut ColourSubmitScratch,
    uploaded: &RuntimeUploadedImageRegistry,
    generation: MaterialGenerationId,
) {
    let epoch = TableEpoch {
        generation,
        replaced_revision: uploaded.replaced_revision(),
    };
    for table in &mut scene_tables.0 {
        table.open_epoch(epoch);
    }
    if scratch.prepared_scene_epoch.generation != generation {
        let revision = scratch.prepared_revision.wrapping_add(1);
        *scratch = Default::default();
        scratch.prepared_revision = revision;
    }
    scratch.prepared_scene_epoch = epoch;
    binding_cache.open_epoch(generation, uploaded.views_revision());
}

struct ResidentCameraRow {
    tech: asset_material::runtime::TechType,
    owner_shape: u64,
    textures: Vec<(u32, u8, Option<asset_material::runtime::RuntimeImageId>)>,
    draws: Vec<PreparedExactDraw>,
}

struct ResidentCameraEpoch {
    roots: [Option<std::sync::Arc<FrameProduct>>; 2],
    generation: MaterialGenerationId,
    replaced_revision: u64,
    format: wgpu::TextureFormat,
    samples: u32,
    sun_ready: bool,
    base_shape: Vec<(u16, usize)>,
}

impl ResidentCameraEpoch {
    fn same(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.replaced_revision == other.replaced_revision
            && self.format == other.format
            && self.samples == other.samples
            && self.sun_ready == other.sun_ready
            && self.base_shape == other.base_shape
            && self
                .roots
                .iter()
                .zip(&other.roots)
                .all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                })
    }
}

#[derive(Default)]
struct ColourPrepareLane {
    held_shape: Option<u64>,
    texture_guards: Vec<(
        u64,
        u32,
        u8,
        Option<asset_material::runtime::RuntimeImageId>,
    )>,
    resident_rows: [Vec<Option<Box<ResidentCameraRow>>>; 2],
    texture_hits: super::ColourBindingLanes,
    bank_intern: ConstantBankIntern,
    arena_pack: ArenaPack,
    executor: MaterialDrawExecutor,
    prepared: Vec<PreparedExactDraw>,
    viewmodel_prepared: Vec<PreparedExactDraw>,
}

#[derive(Default)]
pub(crate) struct ColourSubmitScratch {
    lanes: [ColourPrepareLane; COLOUR_PREPARE_LANES],

    pub(super) prepared: Vec<PreparedExactDraw>,
    next_prepared: Vec<PreparedExactDraw>,
    pub(super) prepared_revision: u64,
    pub(super) bounds_delta_from: Option<u64>,
    pub(super) changed_bounds: Vec<usize>,
    pub(super) recorded_revision: Option<u64>,
    pub(super) retained_pass_runs: super::encode::RetainedPassRuns,
    pub(super) recorded_dependencies: super::ShadowProductDependencies,
    viewmodel_prepared: Vec<PreparedExactDraw>,

    colour_plan: Option<ColourPlan>,
    static_owner_sources: StaticCameraSources,
    resident_epoch: Option<ResidentCameraEpoch>,

    pub(super) prepared_scene_epoch: TableEpoch,
}
