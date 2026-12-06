use super::spawn::WorldSpawnPhase;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) const GPU_QUIET_FRAMES: u32 = 2;

pub(crate) fn overlay_is_quiet(ready: bool, quiet: u32) -> bool {
    ready && quiet >= GPU_QUIET_FRAMES
}

#[derive(Default)]
pub struct WorldGpuWait {
    started: Option<std::time::Instant>,
    quiet: u32,
    pipelines_at_arm: Option<u32>,
    stage: Option<asset_transport::StageHandle>,
    images_stage: Option<asset_transport::StageHandle>,
    pipelines_stage: Option<asset_transport::StageHandle>,
}

impl WorldGpuWait {
    pub fn arm(&mut self, progress: Option<&asset_transport::LoadProgress>) {
        self.started = Some(std::time::Instant::now());
        self.quiet = 0;
        self.pipelines_at_arm = None;
        // A wait that never reached its gate before the world changed under it
        // was interrupted; it did not quietly succeed.
        for stage in [
            self.images_stage.take(),
            self.pipelines_stage.take(),
            self.stage.take(),
        ]
        .into_iter()
        .flatten()
        {
            stage.cancel();
        }
        if let Some(progress) = progress {
            self.images_stage = Some(progress.begin(asset_transport::StageId::GpuTextures, None));
            self.pipelines_stage = Some(progress.begin(asset_transport::StageId::Pipelines, None));
            self.stage = Some(progress.begin(
                asset_transport::StageId::RenderFrames,
                Some(u64::from(GPU_QUIET_FRAMES)),
            ));
        }
    }

    pub(crate) fn quiet(&self) -> u32 {
        self.quiet
    }

    pub(crate) fn pipelines_added(&self, now: u32) -> Option<u32> {
        self.pipelines_at_arm.map(|at| now.saturating_sub(at))
    }

    pub(crate) fn elapsed(&self) -> std::time::Duration {
        self.started
            .map(|at| at.elapsed())
            .unwrap_or(std::time::Duration::ZERO)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct OverlayWarmup {
    pub initialized: bool,
    pub total: u32,
    pub ready: u32,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct WorldGpuReady {
    pub images: bool,
    pub pipelines: bool,
    pub waiting_n: u32,
    pub pipeline_n: u32,
    pub warmup: OverlayWarmup,

    pub working_hits: u32,
    pub working_not_ready: u32,
    pub image_ready_n: u32,
    pub image_need_n: u32,
}

impl WorldGpuReady {
    fn is_ready(&self) -> bool {
        self.images && self.pipelines
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuSubmitDemand {
    pub warm_pipelines: bool,

    pub overlay_gpu_wait: bool,

    pub wants_residency: bool,
    pub pipeline_world_materials: Arc<HashSet<u16>>,
    pub pipeline_smodel_materials: Arc<HashSet<u16>>,
    pub pipeline_demand_revision: u64,
}

/// Producer of the working pipeline demand set. Spawn snapshots are adopted by
/// pointer identity.
#[derive(Clone, Debug, Default)]
pub struct PipelineDemandTracker {
    spawn_world: Arc<HashSet<u16>>,
    spawn_smodel: Arc<HashSet<u16>>,
    revision: u64,
}

impl PipelineDemandTracker {
    fn sync_spawn(&mut self, world: Arc<HashSet<u16>>, smodel: Arc<HashSet<u16>>) {
        if Arc::ptr_eq(&self.spawn_world, &world) && Arc::ptr_eq(&self.spawn_smodel, &smodel) {
            return;
        }
        self.spawn_world = world;
        self.spawn_smodel = smodel;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn snapshot(&self) -> (Arc<HashSet<u16>>, Arc<HashSet<u16>>, u64) {
        (
            self.spawn_world.clone(),
            self.spawn_smodel.clone(),
            self.revision,
        )
    }
}

#[derive(Clone, Debug, Default)]
pub struct GpuLoadProgress {
    pub skin_failure: Option<&'static str>,
    pub presented_at: Option<std::time::Instant>,
    pub waiting_n: u32,
    pub pipeline_n: u32,
    pub warmup: OverlayWarmup,

    pub working_hits: u32,
    pub working_not_ready: u32,

    pub residency: Option<GpuImageResidency>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct GpuImageResidency {
    pub need: u32,
    pub ready: u32,
}

pub fn publish_gpu_submit_demand(frontend: &mut crate::RenderFrontendState) {
    let spawn = &frontend.world_spawn_job;
    let tracker = &mut frontend.pipeline_demand_tracker;
    let demand = &mut frontend.gpu_submit_demand;
    let warm_pipelines = matches!(
        spawn.phase,
        WorldSpawnPhase::Images
            | WorldSpawnPhase::Plan
            | WorldSpawnPhase::WorldTess
            | WorldSpawnPhase::Gpu
    );
    let overlay_gpu_wait = spawn.phase == WorldSpawnPhase::Gpu;
    let spawn_world = spawn.images.pipeline_world_materials.clone();
    let spawn_smodel = spawn.images.pipeline_smodel_materials.clone();
    tracker.sync_spawn(spawn_world, spawn_smodel);
    let (pipeline_world_materials, pipeline_smodel_materials, pipeline_demand_revision) =
        tracker.snapshot();
    *demand = GpuSubmitDemand {
        warm_pipelines,
        overlay_gpu_wait,
        wants_residency: overlay_gpu_wait,
        pipeline_world_materials,
        pipeline_smodel_materials,
        pipeline_demand_revision,
    };
}

pub(crate) fn poll(wait: &mut WorldGpuWait, gpu: Option<&WorldGpuReady>, gap_ms: f32) -> bool {
    if let Some(gpu) = gpu {
        if wait.pipelines_at_arm.is_none() {
            wait.pipelines_at_arm = Some(gpu.pipeline_n);
        }
        // Residency and warmth are gauges: what is on the GPU right now. They
        // may fall between frames, and it is the existing gate — `gpu.images`,
        // `gpu.pipelines` — that says the wait is over, never count equality.
        if let Some(stage) = &wait.images_stage {
            stage.set_total(u64::from(gpu.image_need_n));
            stage.set_completed(u64::from(gpu.image_ready_n));
        }
        if gpu.images
            && let Some(stage) = wait.images_stage.take()
        {
            stage.done();
        }
        if let Some(stage) = &wait.pipelines_stage {
            stage.set_total(u64::from(gpu.warmup.total));
            stage.set_completed(u64::from(gpu.warmup.ready));
        }
        if gpu.pipelines
            && let Some(stage) = wait.pipelines_stage.take()
        {
            stage.done();
        }
    }
    let ready = gpu.is_some_and(|gpu| gpu.is_ready());
    if ready {
        wait.quiet = wait.quiet.saturating_add(1);
    } else {
        wait.quiet = 0;
    }
    if let Some(stage) = &wait.stage {
        stage.set_completed(u64::from(wait.quiet.min(GPU_QUIET_FRAMES)));
    }
    diag::info!(
        World,
        "world spawn slice: phase=gpu quiet={}/{GPU_QUIET_FRAMES} images={} pipelines={} hits={} not_ready={} waiting={} total={} warm={}/{} img={}/{} gap={gap_ms:.1}ms",
        wait.quiet,
        gpu.map(|g| i32::from(g.images)).unwrap_or(-1),
        gpu.map(|g| i32::from(g.pipelines)).unwrap_or(-1),
        gpu.map(|g| g.working_hits as i32).unwrap_or(-1),
        gpu.map(|g| g.working_not_ready as i32).unwrap_or(-1),
        gpu.map(|g| g.waiting_n as i32).unwrap_or(-1),
        gpu.map(|g| g.pipeline_n as i32).unwrap_or(-1),
        gpu.map(|g| g.warmup.ready as i32).unwrap_or(-1),
        gpu.map(|g| g.warmup.total as i32).unwrap_or(-1),
        gpu.map(|g| g.image_ready_n as i32).unwrap_or(-1),
        gpu.map(|g| g.image_need_n as i32).unwrap_or(-1),
    );
    if !overlay_is_quiet(ready, wait.quiet) {
        return false;
    }
    if let Some(stage) = wait.stage.take() {
        stage.done();
    }
    if let Some(stage) = wait.images_stage.take() {
        stage.done();
    }
    if let Some(stage) = wait.pipelines_stage.take() {
        stage.done();
    }
    true
}

pub fn extract_images_ready(
    frontend: &mut crate::RenderFrontendState,
    device: &render_scene::NativeDevice,
) {
    let wants_residency = frontend.gpu_submit_demand.wants_residency;
    if !wants_residency {
        frontend.gpu_load_progress.residency = None;
        return;
    }
    let residency = {
        let mut images = HashSet::new();
        if let Some(handles) = frontend.runtime_image_handles.as_ref() {
            images.extend(
                handles
                    .material_images
                    .iter()
                    .chain(&handles.reflection_probes)
                    .flatten(),
            );
            images.extend(handles.model_lighting.iter());
            for page in handles.lightmaps.iter().flatten() {
                images.extend(
                    page.primary
                        .iter()
                        .chain(&page.secondary)
                        .chain(&page.secondary_b),
                );
                images.extend(
                    [
                        page.ambient_diagnostic.as_ref(),
                        page.directional_diagnostic.as_ref(),
                        page.sun_mask_diagnostic.as_ref(),
                    ]
                    .into_iter()
                    .flatten(),
                );
            }
        }
        GpuImageResidency {
            need: images.len() as u32,
            ready: images
                .iter()
                .filter(|handle| handle.belongs_to(device.wgpu_device()))
                .count() as u32,
        }
    };
    frontend.gpu_load_progress.residency = Some(residency);
}

pub fn consume_gpu_load_progress(
    frontend: &mut crate::RenderFrontendState,
    scene_state: &mut render_scene::RenderSceneState,
) {
    let progress = &frontend.gpu_load_progress;
    let demand = &frontend.gpu_submit_demand;
    let ready = &mut frontend.world_gpu_ready;
    let skin_failure = &mut scene_state.skin_failure;
    let present_ack = &mut scene_state.world_present_ack;
    if skin_failure.reason.is_none() {
        skin_failure.reason = progress.skin_failure;
    }
    if present_ack.at.is_none() {
        present_ack.at = progress.presented_at;
    }

    ready.waiting_n = progress.waiting_n;
    ready.pipeline_n = progress.pipeline_n;
    ready.warmup = progress.warmup;
    ready.working_hits = progress.working_hits;
    ready.working_not_ready = progress.working_not_ready;
    match progress.residency {
        Some(counts) => {
            ready.image_need_n = counts.need;
            ready.image_ready_n = counts.ready;
            ready.images = counts.need > 0 && counts.ready == counts.need;
        }
        None => ready.images = false,
    }
    let job_phase_live = demand.overlay_gpu_wait;
    ready.pipelines = job_phase_live
        && progress.warmup.initialized
        && progress.warmup.ready == progress.warmup.total
        && progress.waiting_n == 0
        && progress.working_hits > 0
        && progress.working_not_ready == 0;
}
