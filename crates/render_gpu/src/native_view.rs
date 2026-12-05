//! Camera compatibility boundary. The camera driver invokes our view schedule;
//! none of its stock scene, tonemapping or upscaling passes run here.
use crate::native_camera_extract::{extract_native_cameras, sort_native_cameras};
use crate::native_surface::{NativePresentedFrames, extract_surface_source};
use crate::native_window_frame::extract_native_window;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::NativeViewPasses;
use frame::render_runtime::{
    NativeFrameDriver, NativeFrameExecution, NativeLayerFrame, NativeRenderRegistration,
};
use gpu_core::wgpu;
use render_contracts::native_outputs::prepare_native_outputs;
use render_contracts::native_view_alloc::prepare_native_view_targets;
use render_contracts::presentation::{clear_native_view, present_native_view};
use render_contracts::surface::prepare_native_surface;
use render_scene::camera_state::{
    Camera, CameraOutputMode, ClearColor, NormalizedRenderTarget, gpu_clear_color,
};
use render_scene::{
    FrameViewTarget as ViewTarget, NativeCommands, NativeTimingRecorder, NativeTimingResults,
};
use render_scene::{NativeAdapter, NativeDevice, NativeQueue};
use render_scene::{NativeMsaa, ViewKind};

pub(crate) type NativeFrameState = render_contracts::NativeFrameState<Entity>;

pub fn register_native_views(app: &mut App) {
    crate::native_capture::register(app);
    let timings = NativeTimingResults::default();
    app.insert_resource(timings.clone());
    app.register_required_components::<Camera, NativeMsaa>()
        .register_required_components::<Camera, frame::render_runtime::SyncNativeRender>();
    let Some(render) = NativeRenderRegistration::get(app) else {
        return;
    };
    render.init_resource::<NativePresentedFrames>();
    let mut renderer = NativeRenderer::default();
    renderer.state.timing_results = timings;
    render.set_execution(renderer);
}

#[derive(Default)]
struct NativeRenderer {
    state: NativeFrameState,
}

impl NativeFrameExecution for NativeRenderer {
    fn initialize(&mut self, world: &mut World) {
        let recorder = gpu_core::timing::TimingRecorder::new(
            world.resource::<NativeDevice>().wgpu_device(),
            world.resource::<NativeQueue>(),
        );
        self.state.timing = Some(NativeTimingRecorder(std::sync::Arc::new(recorder)));
        world.insert_resource(self.state.timing.as_ref().expect("timing recorder").clone());
        world.insert_resource(std::mem::take(&mut self.state.commands));
        crate::drawsurf::initialize_drawsurf(world);
        self.state.commands = world
            .remove_resource::<NativeCommands>()
            .expect("native command batch");
        world.remove_resource::<NativeTimingRecorder>();
    }
    fn transfer(&mut self, main: &mut World, render: &mut World) {
        crate::drawsurf::transfer_drawsurf(main, render);
        extract_output_contracts(main, &mut self.state);
        self.state.source = extract_surface_source(main);
        extract_native_window(main, &mut self.state);
        extract_native_cameras(main, render, &mut self.state.views);
        crate::native_capture::extract_captures(main, &mut self.state);
    }
    fn execute(
        &mut self,
        world: &mut World,
        driver: NativeFrameDriver,
        passes: &mut NativeViewPasses,
    ) {
        world.insert_resource(std::mem::take(&mut self.state.commands));
        world.insert_resource(self.state.timing.as_ref().expect("timing recorder").clone());
        execute_owned_frame(world, &mut self.state, driver, passes);
    }
}

fn execute_owned_frame(
    world: &mut World,
    state: &mut NativeFrameState,
    driver: NativeFrameDriver,
    passes: &mut NativeViewPasses,
) {
    use crate::diag::render_frame_diag::{
        FrameCpuTimings, begin_native_frame, finish_native_frame, stamp_graph_present,
    };
    let started = begin_native_frame(world);
    let mut metrics = FrameCpuTimings::default();
    let stage = std::time::Instant::now();
    crate::drawsurf::prepare_drawsurf_assets(world);
    metrics.prepare_assets = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    sort_native_cameras(world, &mut state.views, &mut state.camera_order);
    metrics.create_views = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    state.outputs.clear();
    let targeted = state.window.0.as_ref().is_some_and(|window| {
        state.camera_order.iter().any(|camera| {
            matches!(camera.target, Some(NormalizedRenderTarget::Window(id)) if id == window.id)
                && matches!(camera.output_mode, CameraOutputMode::Write { .. })
        })
    });
    if let Err(error) = prepare_native_surface(
        state.source.as_ref(),
        &mut state.surface,
        &state.window,
        world.resource::<NativeAdapter>(),
        world.resource::<NativeDevice>().wgpu_device(),
        targeted,
    ) {
        diag::error!(World, "{error}");
    }
    prepare_native_outputs(
        state.views.values().map(|view| &view.camera),
        state.surface.frame.as_ref().map(|(id, frame)| (*id, frame)),
        &state.manual_views,
        &mut state.outputs,
    );
    crate::native_capture::prepare_frame(world, state);
    let updates = prepare_native_view_targets(
        &state.clear,
        world.resource::<NativeDevice>().wgpu_device(),
        &mut state.allocations,
        state
            .views
            .iter()
            .map(|(&id, view)| (id, &view.camera, &view.view, &view.msaa)),
        &state.outputs,
    );
    for (entity, target) in updates {
        state.views.get_mut(&entity).expect("native camera").target = target.clone();
        if let Ok(mut entity) = world.get_entity_mut(entity) {
            if let Some(target) = target {
                entity.insert(target);
            } else {
                entity.remove::<ViewTarget>();
            }
        }
    }
    metrics.prepare_views = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    crate::drawsurf::prepare_drawsurf_frame(world);
    metrics.prepare = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    {
        let _span = perf::span!("render_render", "iw4l.render");
        crate::native_surface::render_native_frame(world, state, passes);
    }
    metrics.render = stage.elapsed().as_secs_f32() * 1000.0;
    stamp_graph_present(world);
    crate::drawsurf::retire_drawsurf_frame(world);
    if let Some(after_present) = driver.after_present {
        after_present(world);
    }
    finish_native_frame(world, started, metrics);
}

/// Explicit render-frame order. Cached system calls are temporary parameter
/// adapters; there is no graph scheduler deciding when these phases run.
pub(crate) fn render_native_graph(
    world: &mut World,
    state: &mut NativeFrameState,
    passes: &mut NativeViewPasses,
) {
    state.frame_number += 1;
    state
        .timing
        .as_ref()
        .expect("timing recorder")
        .0
        .begin_frame(state.frame_number);
    let started = std::time::Instant::now();
    drive_native_views(world, state, passes);
    // The remaining draw adapters append to a temporary resource. Take its
    // complete ordered batch back before recording readback and submission.
    state.commands = world
        .remove_resource::<NativeCommands>()
        .expect("native command batch");
    world.remove_resource::<NativeTimingRecorder>();
    crate::native_capture::record(world, state);
    let render_ms = started.elapsed().as_secs_f32() * 1000.0;
    let pending = state.commands.0.len() as u32;
    let submit = std::time::Instant::now();
    submit_native_views(
        &mut state.commands,
        state.timing.as_ref().expect("timing recorder"),
        &state.timing_results,
        world.resource::<NativeDevice>(),
        world.resource::<NativeQueue>(),
    );
    crate::native_capture::resolve(world, state);
    crate::diag::render_frame_diag::native_graph_submitted(
        world,
        render_ms,
        submit.elapsed().as_secs_f32() * 1000.0,
        pending,
    );
}

fn drive_native_views(
    world: &mut World,
    state: &mut NativeFrameState,
    passes: &mut NativeViewPasses,
) {
    let mut covered = std::collections::HashSet::new();
    for entry in &state.camera_order {
        let entity = entry.id;
        let Some(frame_view) = state.views.get(&entity) else {
            continue;
        };
        let Some(target) = frame_view.target.as_ref() else {
            continue;
        };
        let camera = &frame_view.camera;
        let kind = camera.kind;
        let window = match camera.target {
            Some(NormalizedRenderTarget::Window(window)) => Some(window),
            _ => None,
        };
        let encoder = clear_native_view(
            target,
            world.resource::<NativeDevice>().wgpu_device(),
            state.timing.as_ref().expect("timing recorder").0.as_ref(),
        );
        world
            .resource_mut::<NativeCommands>()
            .0
            .push_encoder(encoder);
        match kind {
            ViewKind::Scene => {
                if let Some(draw) = passes.scene {
                    draw(world, entity);
                }
                if let Some(draw) = passes.geometry_diagnostic {
                    draw(world, entity);
                }
                if let Some(draw) = passes.sun {
                    draw(world, entity);
                }
                if let Some(draw) = passes.effects {
                    draw(world, entity);
                }
                if let Some(draw) = passes.hud {
                    draw(world, entity);
                }
            }
            ViewKind::Overlay => {
                if let Some(draw) = passes.scaled_background.as_mut() {
                    if let Some(encoder) = draw.record(NativeLayerFrame {
                        id: entity,
                        target,
                        device: world.resource::<NativeDevice>(),
                        queue: world.resource::<NativeQueue>(),
                    }) {
                        world
                            .resource_mut::<NativeCommands>()
                            .0
                            .push_encoder(encoder);
                    }
                }
            }
        }
        if let Some(draw) = passes.ui.as_mut() {
            if let Some(encoder) = draw.record(NativeLayerFrame {
                id: entity,
                target,
                device: world.resource::<NativeDevice>(),
                queue: world.resource::<NativeQueue>(),
            }) {
                world
                    .resource_mut::<NativeCommands>()
                    .0
                    .push_encoder(encoder);
            }
        }
        {
            if let Some(encoder) = present_native_view(
                target,
                camera,
                &frame_view.view,
                world.resource::<NativeDevice>().wgpu_device(),
                &state.clear,
                &state.outputs,
                state.timing.as_ref().expect("timing recorder").0.as_ref(),
                &mut state.presenter,
            ) {
                world
                    .resource_mut::<NativeCommands>()
                    .0
                    .push_encoder(encoder);
            }
        }
        if let Some(window) = window
            && camera
                .target
                .as_ref()
                .and_then(|target| state.outputs.get(target))
                .is_some_and(|output| output.needs_present())
        {
            covered.insert(window);
        }
    }
    let Some((entity, view)) = state
        .surface
        .frame
        .as_ref()
        .map(|(entity, frame)| (*entity, frame.view.clone()))
    else {
        return;
    };
    if covered.contains(&entity) {
        state.surface.ready_to_present = true;
        return;
    }
    let initial = state
        .window
        .0
        .as_ref()
        .is_some_and(|window| window.id == entity && window.initial_present);
    if !initial {
        return;
    }
    let clear = gpu_clear_color(state.clear.0, gpu_core::present::SourceColour::Linear);
    let device = world.resource::<NativeDevice>().wgpu_device();
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("native uncovered output"),
    });
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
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
    world
        .resource_mut::<NativeCommands>()
        .0
        .push_encoder(encoder);
    state.surface.ready_to_present = true;
}

fn submit_native_views(
    native: &mut NativeCommands,
    recorder: &NativeTimingRecorder,
    completed: &NativeTimingResults,
    device: &NativeDevice,
    queue: &NativeQueue,
) {
    let mut encoder =
        device
            .wgpu_device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("native timing resolve"),
            });
    let readback = recorder.0.finish(&mut encoder);
    native.0.push_encoder(encoder);
    native.0.submit(queue);
    let completed = completed.clone();
    readback.resolve(move |batch| completed.publish(batch));
}

fn extract_output_contracts(main: &World, state: &mut NativeFrameState) {
    state.clear = *main.resource::<ClearColor>();
    state.manual_views = main.resource::<render_scene::NativeTextureViews>().clone();
}
