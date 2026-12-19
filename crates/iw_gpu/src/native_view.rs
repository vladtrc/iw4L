use crate::contracts::ViewKind;
use crate::contracts::camera_state::{CameraOutputMode, NormalizedRenderTarget, gpu_clear_color};
use crate::contracts::device::NativeGpuHandles;
use crate::contracts::layers::{NativeFrameLayers, NativeLayerFrame};
use crate::contracts::native_camera::order_frame_cameras;
use crate::contracts::native_outputs::prepare_native_outputs;
use crate::contracts::native_view_alloc::prepare_native_view_targets;
use crate::contracts::presentation::{clear_native_view_into, present_native_view_into};
use crate::contracts::surface::prepare_native_surface;
use crate::contracts::{NativeCommands, NativeTimingRecorder, NativeTimingResults};
use crate::contracts::{NativeDevice, NativeQueue};
use crate::native_surface::NativePresentedFrames;
use crate::resources::wgpu;
use crate::{NativeRenderShared, NativeScenePasses};

pub use crate::contracts::NativeFrameState;

#[derive(Default)]
pub struct NativeRenderer {
    state: NativeFrameState,
    gpu: Option<NativeGpuHandles>,
    capture_requests: crate::native_capture::NativeCaptureRequests,
    tiles: crate::drawsurf::ModelLightingTileUploads,
    shared: NativeRenderShared,
    passes: NativeScenePasses,
    drawsurf: bool,
    presented: NativePresentedFrames,
}

impl NativeRenderer {
    pub fn new(gpu: NativeGpuHandles, drawsurf: bool) -> Self {
        let mut renderer = Self::default();
        renderer.drawsurf = drawsurf;
        if drawsurf {
            renderer.passes = crate::drawsurf::new_drawsurf_passes();
        }
        renderer.initialize_gpu(gpu);
        renderer
    }
    pub fn enable_drawsurf(&mut self, skin: crate::SkinSupport) {
        assert!(
            self.gpu.is_none(),
            "drawsurf configuration must precede GPU initialization"
        );
        self.drawsurf = true;
        self.passes = crate::drawsurf::new_drawsurf_passes();
        self.shared.skin_support = skin;
    }
    pub fn drawsurf_enabled(&self) -> bool {
        self.drawsurf
    }
    pub fn set_scene_passes(&mut self, mut passes: NativeScenePasses) {
        if let Some(gpu) = self.gpu.as_ref() {
            passes.initialize(gpu);
        }
        self.passes = passes;
    }
    pub fn gpu_device(&self) -> &NativeDevice {
        &self.gpu.as_ref().expect("native GPU").device
    }
    pub fn set_world_ready(&mut self, ready: bool) {
        self.shared.world_ready = ready;
    }
    pub fn frame_mut(&mut self) -> &mut NativeFrameState {
        &mut self.state
    }
    pub fn shared_mut(&mut self) -> &mut NativeRenderShared {
        &mut self.shared
    }
    pub fn capture_requests(&self) -> crate::native_capture::NativeCaptureRequests {
        self.capture_requests.clone()
    }
    pub fn capture_completions(&self) -> crate::contracts::capture::CaptureCompletions {
        self.state.capture_completions.clone()
    }
    pub fn transfer_pending_captures(&mut self) {
        self.capture_requests.transfer(&mut self.state);
    }
    pub fn apply_scope_boundaries(&mut self, boundaries: frame::scope::ScopeBoundaries) {
        if boundaries.live_scope {
            // The retiring map owns GPU resources as well as CPU products.
            // Drain its final submissions before destroying retained bind
            // tables, pipeline state and texture allocations.
            if let Some(gpu) = &self.gpu {
                if let Err(error) = gpu.device.wgpu_device().poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(5)),
                }) {
                    diag::warn!(Launch, "GPU scope retirement wait: {error}");
                }
            }
            self.shared.reset_live_scope();
            self.tiles = Default::default();
            for pass in [
                &mut self.passes.scene,
                &mut self.passes.sun,
                &mut self.passes.effects,
            ]
            .into_iter()
            .flatten()
            {
                pass.reset();
            }
            diag::trim_allocator_memory();
        }
        if boundaries.live_scope || boundaries.timeline {
            if let Some(hud) = self.passes.hud.as_mut() {
                hud.reset();
            }
        }
    }
    pub fn transfer_hud(&mut self, frame: &crate::contracts::hud_frame::HudTessGpuFrame) {
        if let Some(hud) = self.passes.hud.as_mut() {
            hud.transfer_hud(frame);
        }
    }
    pub fn transfer_tiles(&mut self, writes: &mut crate::contracts::ModelLightingAtlasTileWrites) {
        self.tiles.append(writes);
    }
    pub fn timings(&self) -> NativeTimingResults {
        self.state.timing_results.clone()
    }
    pub fn presented(&self) -> NativePresentedFrames {
        self.presented.clone()
    }
    pub fn initialize_gpu(&mut self, gpu: NativeGpuHandles) {
        let recorder =
            crate::resources::timing::TimingRecorder::new(gpu.device.wgpu_device(), &gpu.queue);
        self.state.timing = Some(NativeTimingRecorder(std::sync::Arc::new(recorder)));
        if self.drawsurf {
            crate::drawsurf::initialize_drawsurf(&mut self.shared, &gpu);
        }
        self.passes.initialize(&gpu);
        self.gpu = Some(gpu);
    }
    pub fn execute_frame(&mut self, layers: &mut NativeFrameLayers) {
        execute_owned_frame(
            &mut self.shared,
            self.gpu.as_ref().expect("native GPU"),
            &mut self.state,
            &mut self.tiles,
            self.drawsurf,
            &mut self.passes,
            layers,
            &self.presented,
        );
    }
}

fn execute_owned_frame(
    shared: &mut NativeRenderShared,
    gpu: &NativeGpuHandles,
    state: &mut NativeFrameState,
    tiles: &mut crate::drawsurf::ModelLightingTileUploads,
    drawsurf: bool,
    passes: &mut NativeScenePasses,
    layers: &mut NativeFrameLayers,
    presented: &NativePresentedFrames,
) {
    let _render_thread = perf::span!("render_thread", "iw4l.render");
    if drawsurf {
        crate::drawsurf::prepare_drawsurf_assets(shared, passes);
    }
    order_frame_cameras(&mut state.views, &mut state.camera_order);
    state.outputs.clear();
    let targeted_window = state.window.0.as_ref().and_then(|window| {
        state
            .camera_order
            .iter()
            .any(|camera| {
                matches!(camera.target, Some(NormalizedRenderTarget::Window(id)) if id == window.id)
                    && matches!(camera.output_mode, CameraOutputMode::Write { .. })
            })
            .then_some(window.id)
    });
    let updates = prepare_native_view_targets(
        &state.clear,
        gpu.device.wgpu_device(),
        &mut state.allocations,
        state
            .views
            .iter()
            .map(|(&id, view)| (id, &view.camera, &view.view, &view.msaa)),
        |target| match target {
            NormalizedRenderTarget::Window(id) => targeted_window == Some(*id),
            NormalizedRenderTarget::TextureView(id) => state.manual_views.contains_key(id),
            NormalizedRenderTarget::None { .. } => false,
        },
    );
    for (id, target) in updates {
        state.views.get_mut(&id).expect("native camera").target = target;
    }
    let depths = state.depth_allocations.prepare(
        gpu.device.wgpu_device(),
        state
            .views
            .iter()
            .map(|(&id, view)| (id, &view.camera, view.scene.as_ref(), &view.msaa)),
    );
    for (id, depth) in depths {
        state.views.get_mut(&id).expect("native camera").depth = depth;
    }
    if drawsurf {
        crate::drawsurf::prepare_drawsurf_frame(
            shared,
            &state.views,
            tiles,
            passes,
            gpu,
            &mut state.commands.0,
        );
    }
    {
        let _span = perf::span!("render_render", "iw4l.render");
        crate::native_surface::render_native_frame(
            shared,
            gpu,
            state,
            passes,
            layers,
            presented,
            targeted_window.is_some(),
        );
    }
    if drawsurf {
        crate::drawsurf::retire_drawsurf_frame(passes, &gpu.queue);
    }
    if shared.world_ready && shared.present_ack.at.is_none() {
        shared.present_ack.at = Some(std::time::Instant::now());
    }
}

/// Explicit render-frame order. Cached system calls are temporary parameter
/// adapters; there is no graph scheduler deciding when these phases run.
pub(crate) fn render_native_graph(
    shared: &mut NativeRenderShared,
    gpu: &NativeGpuHandles,
    state: &mut NativeFrameState,
    passes: &mut NativeScenePasses,
    layers: &mut NativeFrameLayers,
    targeted_window: bool,
) {
    state.frame_number += 1;
    state
        .timing
        .as_ref()
        .expect("timing recorder")
        .0
        .begin_frame(state.frame_number);
    let shared_encoder = {
        let _span = perf::span!("render_drive_views", "iw4l.render");
        drive_native_views(shared, gpu, state, passes, layers, targeted_window)
    };
    let shared_encoder = if state.capture.has_target() {
        if let Some(encoder) = shared_encoder {
            state.commands.0.push_encoder(encoder);
        }
        crate::native_capture::record(&gpu.device, state);
        None
    } else {
        shared_encoder
    };
    {
        let _span = perf::span!("render_submit_present", "iw4l.render");
        submit_native_views(
            &mut state.commands,
            shared_encoder,
            state.timing.as_ref().expect("timing recorder"),
            &state.timing_results,
            &gpu.device,
            &gpu.queue,
        );
    }
    crate::native_capture::resolve(state);
}

fn acquire_and_flush_offscreen(
    gpu: &NativeGpuHandles,
    state: &mut NativeFrameState,
    shared_encoder: &mut Option<wgpu::CommandEncoder>,
    targeted_window: bool,
    surface_acquired: &mut bool,
) {
    if *surface_acquired {
        return;
    }
    *surface_acquired = true;
    // Submit all recorded offscreen work (skinning, shadows, scene, effects, HUD, UI)
    // before blocking on swapchain image acquisition so GPU execution and compositor
    // buffer release overlap with acquire.
    if let Some(encoder) = shared_encoder.take() {
        state.commands.0.push_encoder(encoder);
    }
    if !state.commands.0.is_empty() {
        let _span = perf::span!("render_submit", "iw4l.render");
        state.commands.0.submit(&gpu.queue);
    }
    let _acquire = perf::span!("render_acquire_surface", "iw4l.render");
    if let Err(error) = prepare_native_surface(
        state.source.as_ref(),
        &mut state.surface,
        &state.window,
        &gpu.adapter,
        gpu.device.wgpu_device(),
        targeted_window,
    ) {
        diag::error!(World, "{error}");
    }
    prepare_native_outputs(
        state.views.values().map(|view| &view.camera),
        state.surface.frame.as_ref().map(|(id, frame)| (*id, frame)),
        &state.manual_views,
        &mut state.outputs,
    );
    crate::native_capture::prepare_frame(&gpu.device, state);
}

fn drive_native_views(
    shared: &mut NativeRenderShared,
    gpu: &NativeGpuHandles,
    state: &mut NativeFrameState,
    passes: &mut NativeScenePasses,
    layers: &mut NativeFrameLayers,
    targeted_window: bool,
) -> Option<wgpu::CommandEncoder> {
    let mut covered = [None; 4];
    let mut covered_len = 0usize;
    let mut shared_encoder: Option<wgpu::CommandEncoder> = None;
    let mut surface_acquired = false;
    let camera_count = state.camera_order.len();
    for cam_idx in 0..camera_count {
        let entity = state.camera_order[cam_idx].id;
        let (kind, window) = {
            let Some(frame_view) = state.views.get(&entity) else {
                continue;
            };
            if frame_view.target.is_none() {
                continue;
            }
            let camera = &frame_view.camera;
            let window = match camera.target {
                Some(NormalizedRenderTarget::Window(window)) => Some(window),
                _ => None,
            };
            (camera.kind, window)
        };
        {
            let frame_view = state.views.get(&entity).expect("checked");
            let target = frame_view.target.as_ref().expect("checked");
            let enc = shared_encoder.get_or_insert_with(|| {
                gpu.device
                    .wgpu_device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("native frame"),
                    })
            });
            clear_native_view_into(
                target,
                enc,
                state.timing.as_ref().expect("timing recorder").0.as_ref(),
            );
            match kind {
                ViewKind::Scene => {
                    for (label, draw) in [
                        ("native scene", passes.scene.as_mut()),
                        ("native sun", passes.sun.as_mut()),
                        ("native effects", passes.effects.as_mut()),
                        ("native hud", passes.hud.as_mut()),
                    ] {
                        if let Some(draw) = draw {
                            let mut context = crate::contracts::NativeRenderContext::with_encoder(
                                gpu.device.clone(),
                                state.timing.clone(),
                                label,
                                shared_encoder.take(),
                            );
                            draw.record(shared, entity, frame_view, &mut context, gpu);
                            shared_encoder = context.into_encoder();
                        }
                    }
                }
                ViewKind::Overlay => {
                    if let Some(draw) = layers.scaled_background.as_mut() {
                        let enc = shared_encoder.get_or_insert_with(|| {
                            gpu.device.wgpu_device().create_command_encoder(
                                &wgpu::CommandEncoderDescriptor {
                                    label: Some("native frame"),
                                },
                            )
                        });
                        draw.record(
                            NativeLayerFrame {
                                id: entity,
                                target,
                                device: &gpu.device,
                                queue: &gpu.queue,
                            },
                            enc,
                        );
                    }
                }
            }
            if let Some(draw) = layers.ui.as_mut() {
                let enc = shared_encoder.get_or_insert_with(|| {
                    gpu.device.wgpu_device().create_command_encoder(
                        &wgpu::CommandEncoderDescriptor {
                            label: Some("native frame"),
                        },
                    )
                });
                draw.record(
                    NativeLayerFrame {
                        id: entity,
                        target,
                        device: &gpu.device,
                        queue: &gpu.queue,
                    },
                    enc,
                );
            }
        }
        acquire_and_flush_offscreen(
            gpu,
            state,
            &mut shared_encoder,
            targeted_window,
            &mut surface_acquired,
        );
        {
            let frame_view = state.views.get(&entity).expect("checked");
            let target = frame_view.target.as_ref().expect("checked");
            let camera = &frame_view.camera;
            let enc = shared_encoder.get_or_insert_with(|| {
                gpu.device
                    .wgpu_device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("native present"),
                    })
            });
            present_native_view_into(
                target,
                camera,
                &frame_view.view,
                gpu.device.wgpu_device(),
                &state.clear,
                &state.outputs,
                state.timing.as_ref().expect("timing recorder").0.as_ref(),
                &mut state.presenter,
                enc,
            );
            if let Some(window) = window
                && camera
                    .target
                    .as_ref()
                    .and_then(|target| state.outputs.get(target))
                    .is_some_and(|output| output.needs_present())
            {
                if !covered[..covered_len].contains(&Some(window)) && covered_len < covered.len() {
                    covered[covered_len] = Some(window);
                    covered_len += 1;
                }
            }
        }
    }
    acquire_and_flush_offscreen(
        gpu,
        state,
        &mut shared_encoder,
        targeted_window,
        &mut surface_acquired,
    );
    let Some((entity, view)) = state
        .surface
        .frame
        .as_ref()
        .map(|(entity, frame)| (*entity, frame.view.clone()))
    else {
        return shared_encoder;
    };
    if covered[..covered_len].contains(&Some(entity)) {
        state.surface.ready_to_present = true;
        return shared_encoder;
    }
    let initial = state
        .window
        .0
        .as_ref()
        .is_some_and(|window| window.id == entity && window.initial_present);
    if !initial {
        return shared_encoder;
    }
    let clear = gpu_clear_color(
        state.clear.0,
        crate::resources::present::SourceColour::Linear,
    );
    let device = gpu.device.wgpu_device();
    let enc = shared_encoder.get_or_insert_with(|| {
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("native uncovered output"),
        })
    });
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("native uncovered clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(clear),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    }));
    state.surface.ready_to_present = true;
    shared_encoder
}

fn submit_native_views(
    native: &mut NativeCommands,
    shared_encoder: Option<wgpu::CommandEncoder>,
    recorder: &NativeTimingRecorder,
    completed: &NativeTimingResults,
    device: &NativeDevice,
    queue: &NativeQueue,
) {
    let mut encoder = shared_encoder.unwrap_or_else(|| {
        device
            .wgpu_device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("native timing resolve"),
            })
    });
    let readback = recorder.0.finish(&mut encoder);
    native.0.push_encoder(encoder);
    native.0.submit(queue);
    let completed = completed.clone();
    readback.resolve(move |batch| completed.publish(batch));
}
