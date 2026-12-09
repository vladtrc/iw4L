use super::shadow_prepare::{ShadowLane, open_shadow_table_epoch, prepare_shadow_passes};
use super::{
    CameraPrepareState, ColourPlan, ColourPlanRowRef, ColourRowPlan, ExactColourBindingCache,
    ExactColourGeometry, ExactColourPipeline, ExactFloatZResolve, ExactPipelineRegistry,
    ExactPrepare, ExactPrepareTarget, ExactShadowBindingCache, ExtractedColourRefs,
    ExtractedRenderFrameProducts, FrameProduct, FrameProductKind, FrameProductStatus, Mat4,
    MaterialDrawExecutor, MaterialExecView, MaterialGenerationId, MaterialRefusal, NativeDevice,
    NativeMsaa, NativeQueue, NativeView, PreparedColourRow, PreparedExactDraw,
    PublishedRenderFrame, RetainedDrawKind, RuntimeUploadedImageRegistry, SCENE_DEPTH_FORMAT,
    SceneDepthTexture, SceneGpuBuffers, SceneTextureTable, ShadowSubmitScratch, ShadowTextureTable,
    ShadowmapSpotGpu, ShadowmapSunGpu, TableEpoch, Vec3, Vec4, ViewTarget, as_u32, colour_plan_key,
    colour_row_at, exec_tables, floatz, is_viewmodel_colour_draw, pack_view_globals,
    plan_colour_draw, publish_this_frame_spot_shadow_views, publish_this_frame_sun_shadow_view,
    spot_rt_for_light, spot_shadow_view_missing, sun_shadow_view_missing, world_geometry_key,
};
use crate::contracts::native_camera::{FrameCamera, NativeFrameViews};
use dpvs_iw4::GfxDrawSurf;

fn run_colour_lanes(camera: CameraLane<'_>, shadow: ShadowLane<'_>) {
    let _prepare = perf::span!("colour_prepare", "iw4l.render");
    frame::workers::compute_pool().in_place_scope(|scope| {
        scope.spawn(move |_| prepare_shadow_passes(shadow));
        prepare_camera_colour(camera);
    });
}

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
            camera_scene: &mut state.camera_scene,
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
            shadow_scene: &mut state.shadow_scene,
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
    pub camera_scene: &'a mut SceneGpuBuffers,
    pub scratch: &'a mut ColourSubmitScratch,
    pub texture_table: &'a mut SceneTextureTable,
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
        camera_scene,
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
    if extra_views > 0 {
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
        resident_order: Vec::new(),
        dynamic_order: Vec::new(),
    });
    let tables = [colour, light, emissive];
    let static_geometry = &extracted.world.static_geometry.smodel_draw_rows;
    let old = colour_plan.key;
    let static_geometry_changed = old.world.world_products != plan_key.world.world_products
        || old.world.geometry_generation != plan_key.world.geometry_generation
        || old.world.world_run_revision != plan_key.world.world_run_revision
        || old.smodel_index_count != plan_key.smodel_index_count
        || old.gpu_model_lod != plan_key.gpu_model_lod;
    let mut static_plan_rebuilt = colour_plan.resident_order.is_empty() && static_geometry_changed;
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
        static_plan_rebuilt = true;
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
    if static_plan_rebuilt {
        colour_plan.resident_order.clear();
        for (product, table) in tables.iter().enumerate() {
            let Some(root) = table.camera_static.as_ref() else {
                continue;
            };
            for (id, item) in root.ordered_draws.iter().enumerate() {
                let primary = GfxDrawSurf { packed: item.key }.primary_sort_key();
                if let Some(range) = colour_plan.resident_ranges[product].get(id) {
                    colour_plan
                        .resident_order
                        .extend(range.clone().map(|index| ColourPlanRowRef {
                            product: product as u8,
                            resident: true,
                            index: index as u32,
                            primary,
                        }));
                }
            }
        }
        colour_plan.resident_order.sort_by_key(|row| row.primary);
    }

    let rebuilt_dynamic = static_plan_rebuilt || colour_plan.key != plan_key;
    if rebuilt_dynamic {
        colour_plan.key = plan_key;
        colour_plan.dynamic_rows.clear();
        colour_plan.dynamic_order.clear();
        for (product, table) in tables.iter().enumerate() {
            let static_len = colour_plan.resident_ranges[product].len();
            for (i, item) in table.ordered_draws.iter().enumerate() {
                let id = static_len + i;
                let primary = GfxDrawSurf { packed: item.key }.primary_sort_key();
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
                    .dynamic_order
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
        colour_plan.dynamic_order.sort_by_key(|row| row.primary);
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
    let portal_active = exec_frame.portal.is_some();
    let exec_view = exec_tables(extracted)
        .map(|(catalog, prepared)| MaterialExecView::camera(catalog, prepared, exec_frame));
    let prepare_target = ExactPrepareTarget {
        color: target.main_texture_format(),
        samples,
        depth: SCENE_DEPTH_FORMAT,
        forward_z: false,
    };
    let glass_cull = view_cull_planes(exec_frame.clip_from_world);
    let exit_discard = portal_active
        && super::portal_scene::exit_clip_mode(device.wgpu_device())
            == d3d9_sm3::ExitClipMode::FragmentDiscard;

    let mut executor = std::mem::take(&mut scratch.executor);
    executor.begin_list();

    let table_clear_epoch = texture_table.clear_epoch();
    let mut exact_prepare = ExactPrepare {
        is_scene: true,
        portal_view: None,
        slice_plane: None,
        instance: 0,
        static_draw_mode: false,
        last_all_structured: true,
        slice_groups: Default::default(),
        extracted,
        geometry,
        pipeline_res: pipeline,
        registry,
        device,
        uploaded,
        spot_shadow_select: None,
        sampler_table,
        cached_textures: &mut binding_cache.textures[0],
        texture_table: &mut texture_table.0,
        scene: camera_scene,
    };

    let mut spot_rt_map = [(0u8, 0u8); 8];
    let mut spot_rt_len = 0u8;
    for slot in &products.0.product(FrameProductKind::SpotShadow).spot_slots {
        if (spot_rt_len as usize) < spot_rt_map.len() {
            spot_rt_map[spot_rt_len as usize] =
                (slot.emitted.light_index, slot.emitted.plan.render_target_id);
            spot_rt_len += 1;
        }
    }
    spot_rt_map[..spot_rt_len as usize].sort_unstable();
    let spot_ready_mask = u8::from(uploaded.spot_shadow_rt10.is_some())
        | (u8::from(uploaded.spot_shadow_rt11.is_some()) << 1);

    let resident_epoch = ResidentCameraEpoch {
        roots: [
            colour.camera_static.clone(),
            light.camera_static.clone(),
            emissive.camera_static.clone(),
        ],
        generation: geometry.generation,
        world_products: geometry.static_identity.world_products,
        world_run_revision: products.0.world_run_revision,
        smodel_index_count: geometry.static_identity.smodel_index_count,
        gpu_model_lod: plan_key.gpu_model_lod,
        table_clear_epoch,
        format: prepare_target.color,
        samples,
        sun_ready: sun_shadow_view_ready,
        spot_ready_mask,
        spot_rt_len,
        spot_rt_map,
    };

    let mut row_ctx = RowPrepCtx {
        extracted,
        products,
        colour,
        light,
        emissive,
        geometry,
        uploaded,
        exec_view,
        plan: &colour_plan,
        prepare_target,
        glass_cull,
        sun_shadow_view_ready,
        exit_discard,
    };

    let mut dynamic_prepared = std::mem::take(&mut scratch.dynamic_prepared);
    let mut viewmodel_prepared = std::mem::take(&mut scratch.viewmodel_prepared);
    dynamic_prepared.clear();
    viewmodel_prepared.clear();

    let mut ready_draws = 0u32;
    let mut refused_draws = 0u32;

    let mut rebuilt_static_prefix = false;
    if !portal_active {
        let published_rev = uploaded.published_revision();
        let need_static_rebuild = static_plan_rebuilt
            || scratch
                .resident_epoch
                .as_ref()
                .is_none_or(|held| !held.same(&resident_epoch));
        if need_static_rebuild {
            let _rebuild = perf::span!("camera_static_rebuild", "iw4l.render");
            exact_prepare.scene.reset_static_draws();
            exact_prepare.static_draw_mode = true;
            scratch.resident_opaque.clear();
            scratch.resident_blended.clear();
            scratch.resident_flat_rows.clear();
            scratch.resident_pending_rows.clear();
            scratch.resident_ready = 0;
            scratch.resident_refused = 0;
            let mut row_buf = Vec::new();
            for &row_ref in &colour_plan.resident_order {
                row_buf.clear();
                let outcome = prepare_single_row(
                    &mut row_ctx,
                    &mut exact_prepare,
                    &mut executor,
                    row_ref,
                    &mut row_buf,
                    &mut viewmodel_prepared,
                );
                if outcome.refused > 0 {
                    scratch.resident_pending_rows.push(row_ref);
                    scratch.resident_refused =
                        scratch.resident_refused.saturating_add(outcome.refused);
                } else if outcome.all_structured && !outcome.was_viewmodel {
                    for draw in row_buf.drain(..) {
                        if is_static_opaque_draw(&draw) {
                            scratch.resident_opaque.push(draw);
                        } else {
                            scratch.resident_blended.push((row_ref.primary, draw));
                        }
                    }
                    scratch.resident_ready = scratch.resident_ready.saturating_add(outcome.ready);
                } else {
                    scratch.resident_flat_rows.push(row_ref);
                }
            }
            super::coalesce_exact_draws(&mut scratch.resident_opaque);
            exact_prepare.scene.finalize_static_draws();
            scratch.resident_epoch = Some(resident_epoch);
            scratch.resident_published_rev = published_rev;
            rebuilt_static_prefix = true;
        } else if !scratch.resident_pending_rows.is_empty()
            && scratch.resident_published_rev != published_rev
        {
            // Incrementally admit previously-refused static rows once newly published
            // textures arrive, instead of rebuilding all ~3,800 static draws.
            exact_prepare.static_draw_mode = true;
            let pending = std::mem::take(&mut scratch.resident_pending_rows);
            let mut still_pending = Vec::new();
            let mut added_opaque = false;
            let mut added_blended = false;
            let mut new_refused = 0u32;
            let mut row_buf = Vec::new();
            for row_ref in pending {
                row_buf.clear();
                let outcome = prepare_single_row(
                    &mut row_ctx,
                    &mut exact_prepare,
                    &mut executor,
                    row_ref,
                    &mut row_buf,
                    &mut viewmodel_prepared,
                );
                if outcome.refused > 0 {
                    still_pending.push(row_ref);
                    new_refused = new_refused.saturating_add(outcome.refused);
                } else if outcome.all_structured && !outcome.was_viewmodel {
                    for draw in row_buf.drain(..) {
                        if is_static_opaque_draw(&draw) {
                            scratch.resident_opaque.push(draw);
                            added_opaque = true;
                        } else {
                            scratch.resident_blended.push((row_ref.primary, draw));
                            added_blended = true;
                        }
                    }
                    scratch.resident_ready = scratch.resident_ready.saturating_add(outcome.ready);
                } else {
                    scratch.resident_flat_rows.push(row_ref);
                }
            }
            scratch.resident_pending_rows = still_pending;
            scratch.resident_refused = new_refused;
            scratch.resident_published_rev = published_rev;
            if added_opaque {
                super::coalesce_exact_draws(&mut scratch.resident_opaque);
                rebuilt_static_prefix = true;
            }
            if added_blended {
                scratch
                    .resident_blended
                    .sort_by_key(|(primary, _)| *primary);
            }
            exact_prepare.scene.finalize_static_draws();
        }
        ready_draws = ready_draws.saturating_add(scratch.resident_ready);
        refused_draws = refused_draws.saturating_add(scratch.resident_refused);

        exact_prepare.scene.begin_frame();
        exact_prepare.static_draw_mode = false;

        let mut row_buf = Vec::new();
        for &row_ref in scratch
            .resident_flat_rows
            .iter()
            .chain(&colour_plan.dynamic_order)
        {
            row_buf.clear();
            let outcome = prepare_single_row(
                &mut row_ctx,
                &mut exact_prepare,
                &mut executor,
                row_ref,
                &mut row_buf,
                &mut viewmodel_prepared,
            );
            dynamic_prepared.extend(row_buf.drain(..).map(|draw| (row_ref.primary, draw)));
            ready_draws = ready_draws.saturating_add(outcome.ready);
            refused_draws = refused_draws.saturating_add(outcome.refused);
        }
    } else {
        // Portal frames unfold views dynamically; run all rows through dynamic path.
        exact_prepare.scene.begin_frame();
        exact_prepare.static_draw_mode = false;
        let mut row_buf = Vec::new();
        for &row_ref in colour_plan
            .resident_order
            .iter()
            .chain(&colour_plan.dynamic_order)
        {
            row_buf.clear();
            let outcome = prepare_single_row(
                &mut row_ctx,
                &mut exact_prepare,
                &mut executor,
                row_ref,
                &mut row_buf,
                &mut viewmodel_prepared,
            );
            dynamic_prepared.extend(row_buf.drain(..).map(|draw| (row_ref.primary, draw)));
            ready_draws = ready_draws.saturating_add(outcome.ready);
            refused_draws = refused_draws.saturating_add(outcome.refused);
        }
        dynamic_prepared.sort_by_key(|(primary, _)| *primary);
    }

    drop(exact_prepare);
    scratch.executor = executor;

    // Upload shared GPU buffers + per-view ViewGlobals.
    camera_scene.set_lights(exec_frame, &exec_frame.code_sources, exec_frame.view_origin);
    camera_scene.upload_shared(device, queue);
    camera_scene.upload_view_with(
        0,
        |out| {
            pack_view_globals(
                exec_frame.clip_from_world.unwrap_or(Mat4::IDENTITY),
                exec_frame.view_from_world.unwrap_or(Mat4::IDENTITY),
                exec_frame.viewmodel_clip_from_world,
                exec_frame.view_origin,
                &exec_frame.code_sources,
                out,
            );
        },
        registry,
        device,
        queue,
    );
    if portal_active {
        for (idx, cam_world) in exec_frame.world_cameras.iter().enumerate() {
            if let Some(cam_world) = cam_world {
                camera_scene.upload_view_with(
                    idx + 1,
                    |out| {
                        pack_view_globals(
                            cam_world.clip_from_world,
                            cam_world.view_from_world,
                            None,
                            cam_world.view_origin,
                            &cam_world.code_sources,
                            out,
                        );
                    },
                    registry,
                    device,
                    queue,
                );
            }
        }
    }

    cam.active = true;
    cam.needs_floatz = needs_floatz;
    cam.needs_resolved_scene = needs_resolved_scene;
    cam.ready_draws = ready_draws;
    cam.refused_draws = refused_draws;
    cam.pipeline_not_ready = 0;

    let mut next_tail = std::mem::take(&mut scratch.next_prepared);
    next_tail.clear();
    if !portal_active {
        if !scratch.resident_flat_rows.is_empty() {
            dynamic_prepared.sort_by_key(|(primary, _)| *primary);
        }
        // Keep the coalesced static opaque prefix in place in `scratch.prepared[0..static_len]`
        // so normal frames never clone, re-coalesce, or shift indices of ~3,600 static draws.
        let static_len = scratch.resident_opaque.len();
        let prefix_intact = !rebuilt_static_prefix
            && scratch.prepared_static_prefix_len == static_len
            && scratch.prepared.len() >= static_len;

        next_tail.reserve(
            scratch.resident_blended.len() + dynamic_prepared.len() + viewmodel_prepared.len(),
        );
        let blended_slice = &scratch.resident_blended;
        let mut bi = 0usize;
        for (dyn_primary, dyn_draw) in dynamic_prepared.drain(..) {
            while bi < blended_slice.len() && blended_slice[bi].0 <= dyn_primary {
                next_tail.push(blended_slice[bi].1.clone());
                bi += 1;
            }
            next_tail.push(dyn_draw);
        }
        while bi < blended_slice.len() {
            next_tail.push(blended_slice[bi].1.clone());
            bi += 1;
        }
        next_tail.append(&mut viewmodel_prepared);
        super::coalesce_exact_draws(&mut next_tail);

        if !prefix_intact {
            scratch.prepared.clear();
            scratch.prepared.reserve(static_len + next_tail.len());
            scratch
                .prepared
                .extend(scratch.resident_opaque.iter().cloned());
            scratch.prepared.append(&mut next_tail);
            scratch.prepared_static_prefix_len = static_len;
            scratch.bounds_delta_from = None;
            scratch.changed_bounds.clear();
            scratch.prepared_revision = scratch.prepared_revision.wrapping_add(1);
        } else {
            let old_tail = &scratch.prepared[static_len..];
            let unchanged = old_tail.len() == next_tail.len()
                && old_tail
                    .iter()
                    .zip(&next_tail)
                    .all(|(a, b)| a.same_submission(b));
            if !unchanged {
                scratch.bounds_delta_from = Some(scratch.prepared_revision);
                scratch.changed_bounds.clear();
                scratch
                    .changed_bounds
                    .extend(next_tail.iter().enumerate().filter_map(|(i, next)| {
                        old_tail
                            .get(i)
                            .is_none_or(|old| !next.same_cull_geometry(old))
                            .then_some(static_len + i)
                    }));
                scratch.prepared.truncate(static_len);
                scratch.prepared.append(&mut next_tail);
                scratch.prepared_revision = scratch.prepared_revision.wrapping_add(1);
            }
        }
    } else {
        next_tail.reserve(dynamic_prepared.len() + viewmodel_prepared.len());
        next_tail.extend(dynamic_prepared.drain(..).map(|(_, draw)| draw));
        next_tail.append(&mut viewmodel_prepared);
        super::coalesce_exact_draws(&mut next_tail);
        std::mem::swap(&mut next_tail, &mut scratch.prepared);
        scratch.prepared_static_prefix_len = 0;
        scratch.bounds_delta_from = None;
        scratch.changed_bounds.clear();
        scratch.prepared_revision = scratch.prepared_revision.wrapping_add(1);
    }
    next_tail.clear();
    scratch.next_prepared = next_tail;
    scratch.dynamic_prepared = dynamic_prepared;
    scratch.viewmodel_prepared = viewmodel_prepared;
    scratch.colour_plan = Some(colour_plan);
}

struct RowPrepCtx<'a> {
    extracted: ExtractedColourRefs<'a>,
    products: &'a ExtractedRenderFrameProducts,
    colour: &'a FrameProduct,
    light: &'a FrameProduct,
    emissive: &'a FrameProduct,
    geometry: &'a ExactColourGeometry,
    uploaded: &'a RuntimeUploadedImageRegistry,
    exec_view: Option<MaterialExecView<'a>>,
    plan: &'a ColourPlan,
    prepare_target: ExactPrepareTarget,
    glass_cull: Option<[Vec4; 5]>,
    sun_shadow_view_ready: bool,
    exit_discard: bool,
}

struct RowOutcome {
    ready: u32,
    refused: u32,
    all_structured: bool,
    was_viewmodel: bool,
}

fn is_static_opaque_draw(draw: &PreparedExactDraw) -> bool {
    if draw.after_scene_resolve {
        return false;
    }
    let s1 = draw.state.apply_change_state_1_host();
    let s0 = draw.state.apply_change_state_0_host(false);
    s1.depth_write
        && s1.depth_test_enable
        && s1.polyoffset_level == 0
        && s0.blend.blend_state().is_none()
}

fn prepare_single_row(
    ctx: &mut RowPrepCtx<'_>,
    exact_prepare: &mut ExactPrepare<'_>,
    executor: &mut MaterialDrawExecutor,
    id: ColourPlanRowRef,
    prepared: &mut Vec<PreparedExactDraw>,
    viewmodel_prepared: &mut Vec<PreparedExactDraw>,
) -> RowOutcome {
    let mut outcome = RowOutcome {
        ready: 0,
        refused: 0,
        all_structured: true,
        was_viewmodel: false,
    };
    let planned = ctx.plan.row(id);
    let Some(row) = colour_row_at(
        ctx.colour,
        ctx.light,
        ctx.emissive,
        planned.product,
        planned.draw_index as usize,
    ) else {
        return outcome;
    };
    let live = row.item;
    let admitted_tech = row.tech;
    let admitted_material = row.material;
    if let RetainedDrawKind::Glass { draw, .. } = live.kind
        && let Some(planes) = ctx.glass_cull.as_ref()
        && let Some(&[x, y, z, radius]) = ctx.extracted.frame.glass_mesh_bounds.get(draw as usize)
        && sphere_outside(planes, Vec3::new(x, y, z), radius)
    {
        return outcome;
    }
    let tech = admitted_tech.unwrap_or(planned.technique);
    let row_view = PreparedColourRow {
        item: live,
        world_surf: planned.world_surface_override,
    };
    let expanded;
    let item = match row_view.expanded_item() {
        Some(owned) => {
            expanded = owned;
            &expanded
        }
        None => live,
    };
    let index_span = planned.index_span;
    let mut instances = [None, None];
    if !is_viewmodel_colour_draw(&item.kind, item.key)
        && let Some(portal) = ctx.extracted.frame.exec_frame.portal.as_ref()
        && matches!(item.kind, RetainedDrawKind::XModel { .. })
    {
        for (instance, placement) in portal.entity_instances(&item.kind).into_iter().enumerate() {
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
            &ctx.extracted.frame.exec_frame,
            &item.kind,
            &ctx.products.0.world_run_surfs,
            item.key,
        ) {
            let foreign_world =
                ctx.extracted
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
            if ctx.exit_discard
                && super::portal_scene::exit_class(ctx.extracted, portal_tag, &item.kind)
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
            ) && let Some(view) = ctx.exec_view
            {
                sky_item = *item;
                if let RetainedDrawKind::XModel {
                    ref mut world_from_local,
                    ..
                } = sky_item.kind
                {
                    world_from_local.w_axis = view.in_world(portal_tag).view_origin.extend(1.0);
                }
                &sky_item
            } else {
                item
            };
            let executed = ctx.exec_view.map_or(
                Err(MaterialRefusal::StaleMaterialGeneration {
                    retained: ctx.colour.generation_id,
                    current: ctx.extracted.world.generation,
                }),
                |view| {
                    let view = view.in_world(portal_tag);
                    let admitted = (admitted_tech == Some(tech))
                        .then_some(admitted_material)
                        .flatten();
                    let pipeline = exact_prepare.pipeline_res;
                    executor.execute_admitted_structured(view, item, tech, admitted, |rows| {
                        let vt = usize::from(rows.vertex_type());
                        rows.passes().iter().all(|pass| {
                            pass.port
                                .get(vt)
                                .copied()
                                .flatten()
                                .and_then(|port| pipeline.get(port))
                                .is_some_and(|gpu| gpu.port.module.structured)
                        })
                    })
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
            if viewmodel {
                outcome.was_viewmodel = true;
            }
            let dependencies = super::ShadowProductDependencies::from_execution(execution);
            let spot_select = if dependencies.spot {
                let light = GfxDrawSurf { packed: item.key }.scene_light_index();
                spot_rt_for_light(ctx.products, light)
            } else {
                None
            };
            exact_prepare.spot_shadow_select = spot_select;
            if sun_shadow_view_missing(ctx.sun_shadow_view_ready, dependencies.sun) {
                outcome.refused = outcome.refused.saturating_add(1);
                continue;
            }
            if spot_shadow_view_missing(ctx.uploaded, dependencies.spot, spot_select) {
                outcome.refused = outcome.refused.saturating_add(1);
                continue;
            }
            let dest = if viewmodel {
                &mut *viewmodel_prepared
            } else {
                &mut *prepared
            };
            let dest_start = dest.len();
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
                executor,
                ctx.prepare_target,
                &mut source_cache,
                dependencies,
                dest,
            ) {
                Ok(_) => {
                    if !exact_prepare.last_all_structured {
                        outcome.all_structured = false;
                    }
                    if let Some((start, count)) = index_span {
                        let mut span_ok = true;
                        for draw in &mut dest[dest_start..] {
                            if matches!(draw.tess, super::ExactTessBind::World) {
                                let logical_len =
                                    as_u32(ctx.geometry.static_identity.world_index_count);
                                if start.saturating_add(count) > logical_len {
                                    span_ok = false;
                                    break;
                                }
                                draw.start = start;
                                draw.count = count;
                            } else if matches!(
                                draw.tess,
                                super::ExactTessBind::Smodel | super::ExactTessBind::XModel
                            ) {
                                draw.start = start;
                                draw.count = count;
                            }
                        }
                        if !span_ok {
                            dest.truncate(dest_start);
                            outcome.refused = outcome.refused.saturating_add(1);
                            continue;
                        }
                    }
                    if let Some(variants) = &planned.rigid_variants {
                        for draw in &mut dest[dest_start..] {
                            draw.camera_lod_variants = Some(std::sync::Arc::clone(variants));
                            draw.cull_bounds = planned.rigid_bounds;
                        }
                    }
                    outcome.ready = outcome.ready.saturating_add(1);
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
                    outcome.refused = outcome.refused.saturating_add(1);
                }
            }
        }
    }
    outcome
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
    camera_scene: &'w mut SceneGpuBuffers,
    shadow_scene: &'w mut SceneGpuBuffers,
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
            pipeline: self.pipeline,
            device,
            uploaded,
            camera_scene: self.camera_scene,
            shadow_scene: self.shadow_scene,
            shadowmap: self.shadowmap,
            spotmap: self.spotmap,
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
            dof: self.dof,
            device,
            uploaded,
            floatz: self.floatz,
            resolved_scene: self.resolved_scene,
        })
    }
}

pub(super) struct ColourBindingEpochs<'w> {
    binding_cache: &'w mut ExactColourBindingCache,
    texture_table: &'w mut SceneTextureTable,
    scratch: &'w mut ColourSubmitScratch,
    shadow_binding: &'w mut ExactShadowBindingCache,
    shadow_table: &'w mut ShadowTextureTable,
    shadow_scratch: &'w mut ShadowSubmitScratch,
}

impl ColourBindingEpochs<'_> {
    fn open(&mut self, uploaded: &RuntimeUploadedImageRegistry, generation: MaterialGenerationId) {
        open_scene_table_epoch(
            self.binding_cache,
            self.texture_table,
            self.scratch,
            uploaded,
            generation,
        );
        open_shadow_table_epoch(
            self.shadow_binding,
            self.shadow_table,
            self.shadow_scratch,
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
        camera_scene: &mut state.camera_scene,
        shadow_scene: &mut state.shadow_scene,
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
    camera_scene: &'a mut SceneGpuBuffers,
    shadow_scene: &'a mut SceneGpuBuffers,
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
    install.camera_scene.reset_for_generation(generation);
    install.shadow_scene.reset_for_generation(generation);
    if install.pipeline.ports.is_empty() {
        return None;
    }
    let _sampler_table = install.extracted.world.sampler_table.as_ref()?;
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

fn open_scene_table_epoch(
    binding_cache: &mut ExactColourBindingCache,
    scene_table: &mut SceneTextureTable,
    scratch: &mut ColourSubmitScratch,
    uploaded: &RuntimeUploadedImageRegistry,
    generation: MaterialGenerationId,
) {
    let epoch = TableEpoch {
        generation,
        replaced_revision: uploaded.replaced_revision(),
    };
    scene_table.open_epoch(epoch, uploaded);
    if scratch.prepared_scene_epoch.generation != generation {
        let revision = scratch.prepared_revision.wrapping_add(1);
        *scratch = Default::default();
        scratch.prepared_revision = revision;
    }
    scratch.prepared_scene_epoch = epoch;
    binding_cache.open_epoch(generation, scene_table.clear_epoch());
}

struct ResidentCameraEpoch {
    roots: [Option<std::sync::Arc<FrameProduct>>; 3],
    generation: MaterialGenerationId,
    world_products: frame::WorldProducts,
    world_run_revision: u64,
    smodel_index_count: usize,
    gpu_model_lod: bool,
    table_clear_epoch: u64,
    format: wgpu::TextureFormat,
    samples: u32,
    sun_ready: bool,
    spot_ready_mask: u8,
    spot_rt_len: u8,
    spot_rt_map: [(u8, u8); 8],
}

impl ResidentCameraEpoch {
    fn same(&self, other: &Self) -> bool {
        self.generation == other.generation
            && self.world_products == other.world_products
            && self.world_run_revision == other.world_run_revision
            && self.smodel_index_count == other.smodel_index_count
            && self.gpu_model_lod == other.gpu_model_lod
            && self.table_clear_epoch == other.table_clear_epoch
            && self.format == other.format
            && self.samples == other.samples
            && self.sun_ready == other.sun_ready
            && self.spot_ready_mask == other.spot_ready_mask
            && self.spot_rt_len == other.spot_rt_len
            && self.spot_rt_map[..self.spot_rt_len as usize]
                == other.spot_rt_map[..other.spot_rt_len as usize]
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
pub(crate) struct ColourSubmitScratch {
    executor: MaterialDrawExecutor,

    pub(super) prepared: Vec<PreparedExactDraw>,
    prepared_static_prefix_len: usize,
    next_prepared: Vec<PreparedExactDraw>,
    dynamic_prepared: Vec<(u8, PreparedExactDraw)>,
    viewmodel_prepared: Vec<PreparedExactDraw>,
    pub(super) prepared_revision: u64,
    pub(super) bounds_delta_from: Option<u64>,
    pub(super) changed_bounds: Vec<usize>,
    pub(super) recorded_revision: Option<u64>,
    pub(super) retained_pass_runs: super::encode::RetainedPassRuns,
    pub(super) recorded_dependencies: super::ShadowProductDependencies,

    colour_plan: Option<ColourPlan>,
    resident_epoch: Option<ResidentCameraEpoch>,
    resident_published_rev: u64,
    resident_opaque: Vec<PreparedExactDraw>,
    resident_blended: Vec<(u8, PreparedExactDraw)>,
    resident_flat_rows: Vec<ColourPlanRowRef>,
    resident_pending_rows: Vec<ColourPlanRowRef>,
    resident_ready: u32,
    resident_refused: u32,

    pub(super) prepared_scene_epoch: TableEpoch,
}
