//! Camera compatibility boundary. The camera driver invokes our view schedule;
//! none of its stock scene, tonemapping or upscaling passes run here.
use crate::native_camera_extract::{extract_native_cameras, sort_native_cameras};
use crate::native_outputs::{FrameOutputs, clear_native_outputs, prepare_native_outputs};
use crate::native_surface::{
    NativePresentedFrames, NativeSurfaceState, extract_surface_source, prepare_native_surface,
};
use crate::native_view_alloc::{NativeViewAllocations, prepare_native_view_targets};
use crate::native_window_frame::{NativeWindowFrame, extract_native_window};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::NativeViewPasses;
use frame::render_runtime::{NativeFrameDriver, NativeRenderApp};
use gpu_core::{
    present::{PresentBlitter, PresentKey},
    timing::RecordDiagnostics,
    wgpu,
};
use render_scene::NativeRenderContext as RenderContext;
use render_scene::camera_state::{
    Camera, CameraOutputMode, ClearColor, ClearColorConfig, NormalizedRenderTarget, gpu_clear_color,
};
use render_scene::{
    FrameViewTarget as ViewTarget, NativeCommands, NativeTimingRecorder, NativeTimingResults,
};
use render_scene::{
    NativeCamera, NativeCurrentView, NativeMsaa, NativeSortedCameras, NativeView, NativeViewQuery,
    ViewKind,
};
use render_scene::{NativeDevice, NativeQueue};

pub fn register_native_views(app: &mut App) {
    crate::native_capture::register(app);
    let timings = NativeTimingResults::default();
    app.insert_resource(timings.clone());
    app.register_required_components::<Camera, NativeMsaa>()
        .register_required_components::<Camera, frame::render_runtime::SyncNativeRender>();
    let Some(render) = app.get_sub_app_mut(NativeRenderApp) else {
        return;
    };
    render
        .init_resource::<NativeViewPasses>()
        .init_resource::<NativeSortedCameras>()
        .init_resource::<NativeViewAllocations>()
        .init_resource::<NativeSurfaceState>()
        .init_resource::<NativeWindowFrame>()
        .init_resource::<NativePresentedFrames>()
        .init_resource::<FrameOutputs>()
        .init_resource::<NativeCommands>()
        .init_resource::<ClearColor>()
        .init_resource::<render_scene::NativeTextureViews>()
        .insert_resource(timings);
    let mut driver = render.world_mut().resource_mut::<NativeFrameDriver>();
    driver.initialize = Some(initialize_frame);
    driver.execute = Some(execute_frame);
    driver.transfer_core = Some(transfer_core);
}

fn transfer_core(main: &mut World, render: &mut World) {
    crate::drawsurf::transfer_drawsurf(main, render);
    extract_output_contracts(main, render);
    extract_surface_source(main, render);
    extract_native_window(main, render);
    extract_native_cameras(main, render);
    crate::native_capture::extract_captures(main, render);
}

fn initialize_frame(world: &mut World) {
    world
        .run_system_cached(init_native_timing)
        .expect("native timing initialization");
    crate::drawsurf::initialize_drawsurf(world);
}

fn execute_frame(world: &mut World) {
    use crate::diag::render_frame_diag::{
        FrameCpuTimings, begin_native_frame, finish_native_frame, stamp_graph_present,
    };
    let started = begin_native_frame(world);
    let mut metrics = FrameCpuTimings::default();
    let stage = std::time::Instant::now();
    crate::drawsurf::prepare_drawsurf_assets(world);
    metrics.prepare_assets = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    world
        .run_system_cached(sort_native_cameras)
        .expect("native camera order");
    metrics.create_views = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    world
        .run_system_cached(clear_native_outputs)
        .expect("clear outputs");
    world
        .run_system_cached(prepare_native_surface)
        .expect("native surface frame");
    world
        .run_system_cached(prepare_native_outputs)
        .expect("native output routing");
    crate::native_capture::prepare_frame(world);
    world
        .run_system_cached(prepare_native_view_targets)
        .expect("native view targets");
    metrics.prepare_views = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    crate::drawsurf::prepare_drawsurf_frame(world);
    metrics.prepare = stage.elapsed().as_secs_f32() * 1000.0;
    let stage = std::time::Instant::now();
    {
        let _span = perf::span!("render_render", "iw4l.render");
        crate::native_surface::render_native_frame(world);
    }
    metrics.render = stage.elapsed().as_secs_f32() * 1000.0;
    stamp_graph_present(world);
    crate::drawsurf::retire_drawsurf_frame(world);
    if let Some(after_present) = world.resource::<NativeFrameDriver>().after_present {
        after_present(world);
    }
    finish_native_frame(world, started, metrics);
}

/// Explicit render-frame order. Cached system calls are temporary parameter
/// adapters; there is no graph scheduler deciding when these phases run.
pub(crate) fn render_native_graph(world: &mut World) {
    world
        .run_system_cached(begin_native_timing)
        .expect("begin native timing");
    let started = std::time::Instant::now();
    drive_native_views(world);
    crate::native_capture::record(world);
    let render_ms = started.elapsed().as_secs_f32() * 1000.0;
    let pending = world.resource::<NativeCommands>().0.len() as u32;
    let submit = std::time::Instant::now();
    world
        .run_system_cached(submit_native_views)
        .expect("submit native commands");
    crate::native_capture::resolve(world);
    crate::diag::render_frame_diag::native_graph_submitted(
        world,
        render_ms,
        submit.elapsed().as_secs_f32() * 1000.0,
        pending,
    );
}

pub(crate) fn drive_native_views(world: &mut World) {
    let ordered: Vec<_> = world
        .resource::<NativeSortedCameras>()
        .0
        .iter()
        .map(|camera| camera.entity)
        .collect();
    let passes = *world.resource::<NativeViewPasses>();
    let mut covered = std::collections::HashSet::new();
    for entity in ordered {
        let Some(camera) = world.get::<NativeCamera>(entity) else {
            continue;
        };
        if world.get::<ViewTarget>(entity).is_none() {
            continue;
        }
        let kind = camera.kind;
        let window = match camera.target {
            Some(NormalizedRenderTarget::Window(window)) => Some(window),
            _ => None,
        };
        world.insert_resource(NativeCurrentView(entity));
        world
            .run_system_cached(clear_native_view)
            .expect("clear native view");
        match kind {
            ViewKind::Scene => {
                if let Some(draw) = passes.scene {
                    draw(world);
                }
                if let Some(draw) = passes.geometry_diagnostic {
                    draw(world);
                }
                if let Some(draw) = passes.sun {
                    draw(world);
                }
                if let Some(draw) = passes.effects {
                    draw(world);
                }
                if let Some(draw) = passes.hud {
                    draw(world);
                }
            }
            ViewKind::Overlay => {
                if let Some(draw) = passes.scaled_background {
                    draw(world);
                }
            }
        }
        if let Some(draw) = passes.ui {
            draw(world);
        }
        world
            .run_system_cached(present_native_view)
            .expect("present native view");
        if let Some(window) = window
            && world
                .get::<NativeCamera>(entity)
                .and_then(|camera| camera.target.as_ref())
                .and_then(|target| world.resource::<FrameOutputs>().get(target))
                .is_some_and(|output| output.needs_present())
        {
            covered.insert(window);
        }
    }
    world.remove_resource::<NativeCurrentView>();
    let Some((entity, view)) = world
        .resource::<NativeSurfaceState>()
        .frame
        .as_ref()
        .map(|(entity, frame)| (*entity, frame.view.clone()))
    else {
        return;
    };
    if covered.contains(&entity) {
        world.resource_mut::<NativeSurfaceState>().ready_to_present = true;
        return;
    }
    let initial = world
        .resource::<NativeWindowFrame>()
        .0
        .as_ref()
        .is_some_and(|window| window.id == entity && window.initial_present);
    if !initial {
        return;
    }
    let clear = gpu_clear_color(
        world.resource::<ClearColor>().0,
        gpu_core::present::SourceColour::Linear,
    );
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
    world.resource_mut::<NativeSurfaceState>().ready_to_present = true;
}

fn init_native_timing(mut commands: Commands, device: Res<NativeDevice>, queue: Res<NativeQueue>) {
    commands.insert_resource(NativeTimingRecorder(gpu_core::timing::TimingRecorder::new(
        device.wgpu_device(),
        &queue,
    )));
}

fn begin_native_timing(recorder: Res<NativeTimingRecorder>, mut frame: Local<u64>) {
    *frame += 1;
    recorder.0.begin_frame(*frame);
}

pub(crate) fn submit_native_views(
    mut native: ResMut<NativeCommands>,
    recorder: Res<NativeTimingRecorder>,
    completed: Res<NativeTimingResults>,
    device: Res<NativeDevice>,
    queue: Res<NativeQueue>,
) {
    let mut encoder =
        device
            .wgpu_device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("native timing resolve"),
            });
    let readback = recorder.0.finish(&mut encoder);
    native.0.push_encoder(encoder);
    native.0.submit(&queue);
    let completed = completed.clone();
    readback.resolve(move |batch| completed.publish(batch));
}

fn clear_native_view(view: NativeViewQuery<&ViewTarget>, mut context: RenderContext) {
    let Some(target) = view.into_inner() else {
        return;
    };
    let attachment = target.get_color_attachment();
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = context.command_encoder();
    let span = diagnostics.time_span(encoder, "native_view_clear");
    let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("native view clear"),
        color_attachments: &[Some(attachment)],
        ..Default::default()
    });
    drop(pass);
    span.end(encoder);
}

fn present_native_view(
    view: NativeViewQuery<(&ViewTarget, &NativeCamera, &NativeView)>,
    device: Res<NativeDevice>,
    clear: Res<ClearColor>,
    outputs: Res<FrameOutputs>,
    mut context: RenderContext,
    mut blitter: Local<Option<PresentBlitter>>,
) {
    let Some((target, camera, view)) = view.into_inner() else {
        return;
    };
    let CameraOutputMode::Write {
        blend_state,
        clear_color,
    } = camera.output_mode
    else {
        return;
    };
    let Some(output) = camera
        .target
        .as_ref()
        .and_then(|target| outputs.get(target))
    else {
        return;
    };
    let format = output.view_format;
    let clear_color = match clear_color {
        ClearColorConfig::Default => Some(gpu_clear_color(
            clear.0,
            gpu_core::present::SourceColour::Linear,
        )),
        ClearColorConfig::Custom(color) => Some(gpu_clear_color(
            color,
            gpu_core::present::SourceColour::Linear,
        )),
        ClearColorConfig::None => None,
    };
    let attachment = output.get_attachment(clear_color);
    let blend = blend_state.or_else(|| {
        (camera.sorted_camera_index_for_target > 0).then_some(wgpu::BlendState::ALPHA_BLENDING)
    });
    let source = view.source;
    let device = device.wgpu_device();
    if blitter
        .as_ref()
        .is_none_or(|blitter| !blitter.belongs_to(device))
    {
        *blitter = Some(PresentBlitter::new(device));
    }
    let scissor = camera.viewport;
    let diagnostics = context.diagnostic_recorder();
    let diagnostics = diagnostics.as_deref();
    let encoder = context.command_encoder();
    let span = diagnostics.time_span(encoder, "native_view_present");
    blitter.as_mut().expect("native present").record(
        encoder,
        target.main_texture_view(),
        attachment,
        PresentKey {
            format,
            blend,
            source,
        },
        scissor,
    );
    span.end(encoder);
}

fn extract_output_contracts(main: &World, render: &mut World) {
    *render.resource_mut::<ClearColor>() = *main.resource::<ClearColor>();
    *render.resource_mut::<render_scene::NativeTextureViews>() =
        main.resource::<render_scene::NativeTextureViews>().clone();
}
