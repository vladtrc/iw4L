use super::{
    ArenaPack, Buffer, MaterialGenerationId, PreparedExactDraw, RunPackCache, TableEpoch,
};
use dpvs_iw4::GfxDrawSurf;
use render_frame::native_camera::{FrameCamera, NativeFrameViews};

use super::shadow_prepare::{ShadowLane, open_shadow_table_epoch, prepare_shadow_passes};
use super::{
    COLOUR_PREPARE_LANES, CameraPrepareState, ColourPlan,
    ColourRowPlan, ExactColourBindingCache, ExactColourGeometry,
    ExactColourPipeline, ExactConstantArena, ExactFloatZResolve,
    ExactPipelineRegistry, ExactPrepare, ExactPrepareTarget, ExactShadowBindingCache,
    ExactTessBind, ExtractedColourRefs, ExtractedRenderFrameProducts, FrameProduct,
    FrameProductKind, FrameProductStatus, GpuSubmitRefusal, Mat4, MaterialExecView,
    MaterialRefusal, MaterialRunExecutor, NativeDevice, NativeMsaa, NativeQueue, NativeView,
    PrepareTextureTables, PreparedColourRow, PublishedRenderFrame,
    RetainedDrawKind, RuntimeUploadedImageRegistry, SCENE_DEPTH_FORMAT,
    SamplerTable, SceneDepthTexture, SceneTextureState, SceneTextureTables, ShadowSubmitScratch,
    ShadowTextureTable, ShadowmapSpotArena, ShadowmapSpotGpu, ShadowmapSunArena, ShadowmapSunGpu,
    Vec3, Vec4, ViewTarget, as_u32,
    build_colour_row_plan,
    colour_draw_at, colour_plan_key, colour_tech_at,
    exec_tables, floatz,
    is_viewmodel_colour_draw,
    publish_this_frame_spot_shadow_views, publish_this_frame_sun_shadow_view, resolve_arena_base,
    smodel_skinned, spot_rt_for_light, spot_shadow_view_missing,
    sun_shadow_view_missing, viewmodel_colour_submits_when_pipelines_ready,
     world_geometry_key,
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
    gpu: &render_frame::device::NativeGpuHandles,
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
    if colour.ordered_draws.is_empty()
        && light.ordered_draws.is_empty()
        && emissive.ordered_draws.is_empty()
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
    );
    let colour_plan_rebuilt = scratch
        .colour_plan
        .as_ref()
        .is_none_or(|plan| plan.key != plan_key);
    if colour_plan_rebuilt {
        let row_plan = scratch
            .colour_plan
            .take()
            .map(|plan| plan.row_plan)
            .unwrap_or_default();
        scratch.colour_plan = Some(ColourPlan {
            key: plan_key,
            row_plan,
        });
    }
    let mut colour_plan = scratch
        .colour_plan
        .take()
        .expect("colour pack plan is filled");
    if colour_plan_rebuilt {
        build_colour_row_plan(
            colour,
            light,
            emissive,
            world_run_surfs,
            &geometry.world_surface_ranges,
            &geometry.smodel_surface_ranges,
            &geometry.xmodel_surface_ranges,
            &mut colour_plan.row_plan,
        );
    }
    let exec_frame = &extracted.frame.exec_frame;
    let camera_cache_key = (!colour_plan_rebuilt
        && exec_frame.portal.is_none()
        && !scratch.prepared.is_empty())
    .then(|| {
        camera_prepared_cache_key(
            plan_key,
            geometry.generation,
            uploaded.views_revision(),
            uploaded.replaced_revision(),
            target.main_texture_format(),
            samples,
            sun_shadow_view_ready,
            colour.list_digest,
            light.list_digest,
            emissive.list_digest,
            extracted.frame,
        )
    });
    if let Some(key) = camera_cache_key
        && let Some(cached) = scratch.cached_camera.as_ref()
        && cached.key == key
        && cached.scene_epoch == scratch.prepared_scene_epoch
    {
        cam.active = true;
        cam.needs_floatz = needs_floatz;
        cam.needs_resolved_scene = needs_resolved_scene;
        cam.ready_draws = cached.ready_draws;
        scratch.colour_plan = Some(colour_plan);
        return;
    }
    let exec_view = exec_tables(extracted)
        .map(|(catalog, prepared)| MaterialExecView::camera(catalog, prepared, exec_frame));
    let prepare_target = ExactPrepareTarget {
        color: target.main_texture_format(),
        samples,
        depth: SCENE_DEPTH_FORMAT,
        forward_z: false,
    };
    // Existing slot words remain valid throughout this frame. Only new entries
    // need to touch the shared lock. Merge them back after all lanes join.
    let mut cached_textures = std::mem::take(&mut binding_cache.textures);
    let textures = std::sync::RwLock::new(SceneTextureState {
        slots: Default::default(),
        tables: std::mem::take(&mut texture_table.0),
    });
    let skinned = std::sync::Mutex::new(std::mem::take(&mut scratch.skinned_tess));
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
        skinned: &skinned,
        exec_view,
        prepare_target,
        glass_cull: view_cull_planes(exec_frame.clip_from_world),
        sun_shadow_view_ready,
    };
    let rows = colour_plan.row_plan.as_slice();
    let share = rows.len().div_ceil(COLOUR_PREPARE_LANES).max(1);
    let mut tallies: [Option<CameraRowTally>; COLOUR_PREPARE_LANES] = Default::default();
    frame::workers::compute_pool().in_place_scope(|scope| {
        let mut work = scratch.lanes.iter_mut().zip(tallies.iter_mut()).enumerate();
        let first = work.next();
        for (index, (lane, tally)) in work {
            let input = &input;
            let rows = lane_rows(rows, share, index);
            scope.spawn(move |_| {
                *tally = Some(prepare_camera_rows(input, rows, lane, index as u8));
            });
        }
        if let Some((index, (lane, tally))) = first {
            let rows = lane_rows(rows, share, index);
            *tally = Some(prepare_camera_rows(&input, rows, lane, index as u8));
        }
    });
    // Queue staging and buffer creation share backend locks. Publish only
    // after the parallel CPU preparation has joined, in lane order.
    for (lane, gpu) in scratch
        .lanes
        .iter_mut()
        .zip(&mut constant_arena.gpu)
    {
        if lane.prepared.is_empty() && lane.pending_viewmodel_prepared.is_empty() {
            continue;
        }
        let layout = lane
            .prepared
            .iter()
            .chain(&lane.pending_viewmodel_prepared)
            .find_map(|draw| pipeline.get(draw.port).map(|port| &port.constants_layout));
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
    scratch.skinned_tess = skinned
        .into_inner()
        .expect("skinned static model cache is never poisoned");

    // Draw order is row order only while lanes take contiguous shares and are
    // concatenated in lane order.
    let mut tally = CameraRowTally::default();
    for lane_tally in tallies.into_iter().flatten() {
        tally.absorb(lane_tally);
    }
    let mut prepared = std::mem::take(&mut scratch.prepared);
    let mut pending_viewmodel_prepared = std::mem::take(&mut scratch.pending_viewmodel_prepared);
    prepared.clear();
    pending_viewmodel_prepared.clear();
    for lane in &mut scratch.lanes {
        prepared.append(&mut lane.prepared);
        pending_viewmodel_prepared.append(&mut lane.pending_viewmodel_prepared);
    }
    let CameraRowTally {
        mut ready_draws,
        mut refused_draws,
        mut pipeline_not_ready,
        viewmodel_pipeline_gap,
        pending_viewmodel_n,
    } = tally;
    let viewmodel_held = if viewmodel_pipeline_gap {
        pending_viewmodel_n
    } else {
        0
    };
    if viewmodel_colour_submits_when_pipelines_ready(viewmodel_pipeline_gap) {
        ready_draws = ready_draws
            .saturating_add(pending_viewmodel_n);
        prepared.append(&mut pending_viewmodel_prepared);
    } else {
        refused_draws = refused_draws.saturating_add(viewmodel_held);
        pipeline_not_ready =
            pipeline_not_ready.saturating_add(viewmodel_held);
    }

    cam.active = true;
    cam.needs_floatz = needs_floatz;
    cam.needs_resolved_scene = needs_resolved_scene;
    cam.ready_draws = ready_draws;
    cam.refused_draws = refused_draws;
    cam.pipeline_not_ready = pipeline_not_ready;
    scratch.prepared = prepared;
    scratch.prepared_revision = scratch.prepared_revision.wrapping_add(1);
    scratch.pending_viewmodel_prepared = pending_viewmodel_prepared;
    if refused_draws == 0
        && pipeline_not_ready == 0
        && viewmodel_held == 0
        && exec_frame.portal.is_none()
        && !scratch.prepared.is_empty()
    {
        scratch.cached_camera = Some(CachedCameraPrepare {
            key: camera_prepared_cache_key(
                plan_key,
                geometry.generation,
                uploaded.views_revision(),
                uploaded.replaced_revision(),
                target.main_texture_format(),
                samples,
                sun_shadow_view_ready,
                colour.list_digest,
                light.list_digest,
                emissive.list_digest,
                extracted.frame,
            ),
            scene_epoch: scratch.prepared_scene_epoch,
            ready_draws,
        });
    } else {
        scratch.cached_camera = None;
    }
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
    if colour.ordered_draws.is_empty()
        && light.ordered_draws.is_empty()
        && emissive.ordered_draws.is_empty()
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
            gpu.bind_group = None;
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
    skinned: &'a std::sync::Mutex<smodel_skinned::SmodelSkinnedTess>,
    exec_view: Option<MaterialExecView<'a>>,
    prepare_target: ExactPrepareTarget,
    glass_cull: Option<[Vec4; 5]>,
    sun_shadow_view_ready: bool,
}

fn lane_rows(rows: &[ColourRowPlan], share: usize, index: usize) -> &[ColourRowPlan] {
    let start = index.saturating_mul(share).min(rows.len());
    let end = start.saturating_add(share).min(rows.len());
    &rows[start..end]
}

#[derive(Default)]
struct CameraRowTally {
    ready_draws: u32,
    refused_draws: u32,
    pipeline_not_ready: u32,
    viewmodel_pipeline_gap: bool,
    pending_viewmodel_n: u32,
}

impl CameraRowTally {
    fn absorb(&mut self, next: Self) {
        self.ready_draws = self.ready_draws.saturating_add(next.ready_draws);
        self.refused_draws = self.refused_draws.saturating_add(next.refused_draws);
        self.pipeline_not_ready = self.pipeline_not_ready.saturating_add(next.pipeline_not_ready);
        self.viewmodel_pipeline_gap |= next.viewmodel_pipeline_gap;
        self.pending_viewmodel_n = self.pending_viewmodel_n.saturating_add(next.pending_viewmodel_n);
    }
}

fn prepare_camera_rows(
    input: &CameraRowsInput<'_>,
    rows: &[ColourRowPlan],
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
        skinned,
        exec_view,
        prepare_target,
        glass_cull,
        sun_shadow_view_ready,
    } = *input;
    let exit_discard = extracted.frame.exec_frame.portal.is_some()
        && super::portal_scene::exit_clip_mode(device.wgpu_device())
            == d3d9_sm3::ExitClipMode::FragmentDiscard;
    let mut ready_draws = 0u32;
    let mut refused_draws = 0u32;
    let mut pipeline_not_ready = 0u32;
    let mut viewmodel_pipeline_gap = false;
    let mut pending_viewmodel_n = 0u32;
    let mut prepared = std::mem::take(&mut lane.prepared);
    let mut pending_viewmodel_prepared = std::mem::take(&mut lane.pending_viewmodel_prepared);
    prepared.clear();
    pending_viewmodel_prepared.clear();
    lane.arena_pack.begin_list();
    let mut executor = std::mem::take(&mut lane.executor);
    executor.begin_list();
    let run_pack = std::mem::take(&mut lane.run_pack);
    for slots in &mut lane.texture_hits {
        slots.clear();
    }
    let mut exact_prepare = ExactPrepare {
        portal_view: None,
        slice_plane: None,
        instance: 0,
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
        run_pack,
        skinned_tess: None,
        skinned_shared: Some(skinned),
    };
    exact_prepare.run_pack.begin_pack_intern_frame();
    for planned in rows {
        let Some(live) = colour_draw_at(colour, light, emissive, planned.draw_index as usize)
        else {
            continue;
        };
        if let RetainedDrawKind::Glass { draw, .. } = live.kind
            && let Some(planes) = glass_cull.as_ref()
            && let Some(&[x, y, z, radius]) = extracted.frame.glass_mesh_bounds.get(draw as usize)
            && sphere_outside(planes, Vec3::new(x, y, z), radius)
        {
            continue;
        }
        let tech = colour_tech_at(colour, light, emissive, planned.draw_index as usize)
            .unwrap_or(planned.technique);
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
                    render_material::TechType(lighting_iw4::without_sun_shadow(tech.0))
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
                let item = if matches!(item.kind, RetainedDrawKind::XModel { object_id: u16::MAX, .. })
                    && let Some(view) = exec_view
                {
                    sky_item = *item;
                    if let RetainedDrawKind::XModel { ref mut world_from_local, .. } = sky_item.kind {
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
                        let vertex_type = MaterialRunExecutor::vertex_type(view, item, tech);
                        executor.execute(view, item, tech, vertex_type, true)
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
                    &mut pending_viewmodel_prepared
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
                                    let logical_len = as_u32(geometry.static_identity.world_index_count);
                                    if start.saturating_add(count) > logical_len {
                                        span_ok = false;
                                        break;
                                    }
                                    draw.start = start;
                                    draw.count = count;
                                } else if matches!(
                                    draw.tess,
                                    ExactTessBind::Smodel
                                        | ExactTessBind::XModel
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
                        if viewmodel {
                            pending_viewmodel_n = pending_viewmodel_n.saturating_add(1);
                        } else {
                            ready_draws = ready_draws.saturating_add(1);
                        }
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
                        if matches!(cause, GpuSubmitRefusal::PipelineNotReady) {
                            if !extracted.frame.warm_pipelines && std::env::var_os("IW4L_VISUAL_GOLDEN").is_some_and(|v| v == "1") {
                                diag::warn_once!(World, "visual-golden pipeline wait: material={:?} tech={}", item.material_id, tech.0);
                            }
                            pipeline_not_ready = pipeline_not_ready.saturating_add(1);
                        }
                        if viewmodel && matches!(cause, GpuSubmitRefusal::PipelineNotReady) {
                            viewmodel_pipeline_gap = true;
                        }
                    }
                }
            }
        }
    }
    exact_prepare.run_pack.sweep_pack_intern();
    lane.run_pack = std::mem::take(&mut exact_prepare.run_pack);
    drop(exact_prepare);
    lane.executor = executor;

    if !prepared.is_empty() || !pending_viewmodel_prepared.is_empty() {
        let reserved = lane.arena_pack.reserve_identity();
        for draw in prepared.iter_mut().chain(&mut pending_viewmodel_prepared) {
            // Camera preparation interns both constant paths immediately;
            // only the final identity reservation is unknown until the list ends.
            let base = draw
                .constant_base
                .as_mut()
                .expect("camera draw has arena constants");
            *base = resolve_arena_base(*base, reserved);
            draw.arena_lane = lane_index;
        }
    }
    lane.prepared = prepared;
    lane.pending_viewmodel_prepared = pending_viewmodel_prepared;
    CameraRowTally {
        ready_draws,
        refused_draws,
        pipeline_not_ready,
        viewmodel_pipeline_gap,
        pending_viewmodel_n,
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
    scratch.prepared_scene_epoch = epoch;
    binding_cache.open_epoch(generation, uploaded.views_revision());
}

#[derive(Default)]
struct ColourPrepareLane {
    texture_hits: super::ColourBindingLanes,
    run_pack: RunPackCache,
    arena_pack: ArenaPack,
    executor: MaterialRunExecutor,
    prepared: Vec<PreparedExactDraw>,
    pending_viewmodel_prepared: Vec<PreparedExactDraw>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CameraPreparedCacheKey {
    plan_key: super::ColourPlanKey,
    generation: MaterialGenerationId,
    views_revision: u64,
    replaced_revision: u64,
    target_format: wgpu::TextureFormat,
    samples: u32,
    sun_shadow_view_ready: bool,
    frame_hash: u64,
}

struct CachedCameraPrepare {
    key: CameraPreparedCacheKey,
    scene_epoch: TableEpoch,
    ready_draws: u32,
}

#[allow(clippy::too_many_arguments)]
fn camera_prepared_cache_key(
    plan_key: super::ColourPlanKey,
    generation: MaterialGenerationId,
    views_revision: u64,
    replaced_revision: u64,
    target_format: wgpu::TextureFormat,
    samples: u32,
    sun_shadow_view_ready: bool,
    colour_digest: u64,
    light_digest: u64,
    emissive_digest: u64,
    frame: &PublishedRenderFrame,
) -> CameraPreparedCacheKey {
    let exec_frame = &frame.exec_frame;
    let mut h: u64 = 0xcbf29ce484222325;
    let mut mix = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x100000001b3);
    };
    for revision in frame.frame_products.0.camera_payload_revision {
        mix(revision);
    }
    for revision in [frame.xmodel_revision, frame.xmodel_topology_revision, frame.fx_revision,
        frame.particle_cloud_revision, frame.mark_mesh_revision, frame.glass_mesh_revision] {
        mix(revision);
    }
    mix(colour_digest);
    mix(light_digest);
    mix(emissive_digest);
    for f in exec_frame.view_origin.to_array() {
        mix(u64::from(f.to_bits()));
    }
    if let Some(m) = exec_frame.clip_from_world {
        for f in m.to_cols_array() {
            mix(u64::from(f.to_bits()));
        }
    }
    if let Some(m) = exec_frame.view_from_world {
        for f in m.to_cols_array() {
            mix(u64::from(f.to_bits()));
        }
    }
    if let Some(m) = exec_frame.viewmodel_clip_from_world {
        for f in m.to_cols_array() {
            mix(u64::from(f.to_bits()));
        }
    }
    mix(u64::from(exec_frame.xmodel_lighting_base));
    // Quantize shader time to 60 Hz so static/steady frames at 500+ FPS reuse
    // prepared camera lanes cleanly while animated shaders stay smooth at 60 Hz.
    mix(u64::from((exec_frame.float_time * 60.0) as u32));
    mix(exec_frame.primary_lights.len() as u64);
    mix(exec_frame.local_light_bindings.len() as u64);
    CameraPreparedCacheKey {
        plan_key,
        generation,
        views_revision,
        replaced_revision,
        target_format,
        samples,
        sun_shadow_view_ready,
        frame_hash: h,
    }
}

#[derive(Default)]
pub(crate) struct ColourSubmitScratch {
    lanes: [ColourPrepareLane; COLOUR_PREPARE_LANES],

    pub(super) prepared: Vec<PreparedExactDraw>,
    pub(super) prepared_revision: u64,
    pub(super) recorded_revision: Option<u64>,
    pub(super) retained_pass_runs: super::encode::RetainedPassRuns,
    pub(super) recorded_dependencies: super::ShadowProductDependencies,
    pending_viewmodel_prepared: Vec<PreparedExactDraw>,

    colour_plan: Option<ColourPlan>,
    cached_camera: Option<CachedCameraPrepare>,

    skinned_tess: smodel_skinned::SmodelSkinnedTess,

    pub(super) prepared_scene_epoch: TableEpoch,

}

impl ColourSubmitScratch {
    pub(super) fn invalidate_filtered_camera(&mut self) {
        self.cached_camera = None;
        self.prepared_revision = self.prepared_revision.wrapping_add(1);
    }

    pub(super) fn upload_skinned(
        &mut self,
        device: &NativeDevice,
        queue: &NativeQueue,
    ) -> CameraSkinnedBuffers {
        self.skinned_tess.upload(device, queue);
        CameraSkinnedBuffers {
            vertex: self.skinned_tess.vertex_buffer().cloned(),
            index: self.skinned_tess.index_buffer().cloned(),
            lighting: self.skinned_tess.vertex_lighting_buffer().cloned(),
        }
    }
}

pub(super) struct CameraSkinnedBuffers {
    pub(super) vertex: Option<Buffer>,
    pub(super) index: Option<Buffer>,
    pub(super) lighting: Option<Buffer>,
}
