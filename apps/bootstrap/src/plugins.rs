use audio::AudioPlugin;
use bevy::{
    log::LogPlugin,
    prelude::*,
    render::{
        RenderPlugin as BevyRenderPlugin,
        pipelined_rendering::PipelinedRenderingPlugin,
        renderer::{RenderAdapter, RenderAdapterInfo, RenderDevice, RenderInstance, RenderQueue},
        settings::RenderCreation,
    },
};
use bots::BotsPlugin;
use console::ConsolePlugin;
use frame::RuntimeRole;
use hud::HudPlugin;
use net::NetPlugin;
use render::RenderPlugin;
use replay::ReplayPlugin;
use session::SessionPlugin;
use ui::UiPlugin;

pub fn add_runtime_plugins(app: &mut App) {
    add_runtime_plugins_with_role(app, RuntimeRole::Listen);
}

pub fn add_runtime_plugins_with_role(app: &mut App, role: RuntimeRole) {
    let net = match role {
        RuntimeRole::Listen => NetPlugin::listen(),
        RuntimeRole::Dedicated => NetPlugin::dedicated(),
        RuntimeRole::Client => NetPlugin::client(),
        RuntimeRole::Replay => NetPlugin::replay(),
    };
    app.insert_resource(audio::AudioRuntime::new(
        role != RuntimeRole::Dedicated && !audio::AudioSilent::active(),
    ));
    app.add_plugins(UiPlugin)
        .add_plugins(ConsolePlugin)
        .add_plugins(net)
        .add_plugins((BotsPlugin, HudPlugin))
        .add_plugins(AudioPlugin)
        .add_plugins(ReplayPlugin)
        .add_plugins(theater::TheaterPlugin)
        .add_plugins(RenderPlugin)
        .add_plugins(SessionPlugin);

    if let Some(render_app) = app.get_sub_app_mut(bevy::render::RenderApp) {
        // Measured: multithreaded render schedules compete with camera prepare's own
        // frame preparation lanes for the same workers and lose ~5% fps.
        render_app.edit_schedule(bevy::render::renderer::RenderGraph, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        render_app.edit_schedule(frame::NativeSceneView, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        render_app.edit_schedule(frame::NativeOverlayView, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        render_app.edit_schedule(bevy::render::Render, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        render_app.edit_schedule(bevy::render::ExtractSchedule, |schedule| {
            schedule.set_executor(bevy::ecs::schedule::SingleThreadedExecutor::new());
        });
        if cfg!(target_os = "macos") && pipelined_rendering() {
            // The Metal surface must be created on the main thread; pipelined, only
            // extraction runs there. Window extraction inserts `ExtractedWindow`
            // through commands, so they are applied first or the first frame finds
            // no window here and the render thread creates the surface instead.
            render_app.add_systems(
                bevy::render::ExtractSchedule,
                (
                    bevy::ecs::schedule::ApplyDeferred,
                    bevy::render::view::create_surfaces
                        .run_if(bevy::render::view::need_surface_configuration),
                )
                    .chain()
                    .after(bevy::render::camera::extract_cameras),
            );
        }
    }
}

pub fn assemble_listen_app() -> App {
    let mut app = App::new();
    app.add_plugins(default_plugins_with_quiet_log(WindowPlugin {
        primary_window: None,
        ..default()
    }));
    add_runtime_plugins(&mut app);
    app
}

pub fn default_plugins_with_quiet_log(mut window: WindowPlugin) -> bevy::app::PluginGroupBuilder {
    if let Some(primary) = window.primary_window.as_mut() {
        primary.desired_maximum_frame_latency = core::num::NonZeroU32::new(frame_latency());
    }
    let mut options = gpu_core::device::GpuOptions::from_env();
    use gpu_core::wgpu::Features;
    options.required = Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES
        | Features::TEXTURE_FORMAT_16BIT_NORM
        | Features::TEXTURE_COMPRESSION_BC
        | Features::POLYGON_MODE_LINE
        | Features::TEXTURE_BINDING_ARRAY
        | Features::SAMPLED_TEXTURE_AND_STORAGE_BUFFER_ARRAY_NON_UNIFORM_INDEXING
        | Features::PARTIALLY_BOUND_BINDING_ARRAY;
    let gpu = std::sync::Arc::new(
        futures_lite::future::block_on(gpu_core::device::GpuRuntime::open(&options))
            .unwrap_or_else(|error| panic!("native renderer initialization: {error}")),
    );
    diag::info!(
        Launch,
        "native GPU: {} ({:?})",
        gpu.info.name,
        gpu.info.backend
    );
    let renderer = RenderCreation::manual(
        RenderDevice::from(gpu.device.clone()),
        RenderQueue::new(gpu.queue.clone()),
        RenderAdapterInfo::new(gpu.info.clone()),
        RenderAdapter::new(gpu.adapter.clone()),
        RenderInstance::new(gpu.instance.clone()),
    );
    let plugins = DefaultPlugins
        .set(window)
        .disable::<PipelinedRenderingPlugin>()
        .set(LogPlugin {
            filter: "warn,iw4l=info".into(),
            level: bevy::log::Level::WARN,
            ..default()
        })
        .set(BevyRenderPlugin {
            render_creation: renderer,
            // Legacy stock preparation still queues pipelines. Do not leave
            // driver compilation tasks running beyond native shutdown.
            synchronous_pipeline_compilation: true,
            ..default()
        })
        .add(NativeGpuOwner(gpu));
    if pipelined_rendering() {
        plugins.add(crate::native_render_worker::NativeRenderWorkerPlugin)
    } else {
        plugins
    }
}

/// One application-owned generation keeps native GPU resources alive across
/// the remaining render adapter's extraction and submission boundary.
#[derive(Resource, Clone)]
pub(crate) struct NativeGpuOwner(pub std::sync::Arc<gpu_core::device::GpuRuntime>);

impl Plugin for NativeGpuOwner {
    fn build(&self, app: &mut App) {
        app.insert_resource(self.clone());
    }
}

const PIPELINED_RENDERING_ENV: &str = "IW4L_PIPELINED_RENDERING";

/// Overlap rendering with the next main frame. Extraction remains the ownership
/// boundary; the bounded render channel permits one outstanding frame.
/// Set IW4L_PIPELINED_RENDERING=0 for synchronous presentation.
fn pipelined_rendering() -> bool {
    match std::env::var_os(PIPELINED_RENDERING_ENV) {
        None => true,
        Some(_) => perf::switch(PIPELINED_RENDERING_ENV),
    }
}

const FRAME_LATENCY_ENV: &str = "IW4L_FRAME_LATENCY";

/// How many frames the surface is asked to let the CPU run ahead of the GPU.
///
/// wgpu calls this a hint and the backend is free to clamp it: on Vulkan it is
/// bound to the number of swapchain images, so a run that asked for two did
/// not necessarily get two, and only a measurement says which. One is the
/// default because it is what the runtime shipped, except on macOS: there a
/// latency of one leaves a single free drawable, so the render thread waits for
/// the display before every frame and pipelined rendering gains nothing. The
/// variable exists so the other arm needs no rebuild, and the manifest records
/// the number that was asked for — never the number the driver granted, which
/// this process cannot read back.
///
/// The value is a count, not a switch: anything unparseable or zero is the
/// default, and says so rather than silently picking an arm. Read once, so the
/// window and the manifest cannot disagree and the complaint is made once.
pub(crate) fn frame_latency() -> u32 {
    const DEFAULT: u32 = if cfg!(target_os = "macos") { 2 } else { 1 };
    static FRAMES: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *FRAMES.get_or_init(|| {
        let Some(asked) = std::env::var_os(FRAME_LATENCY_ENV) else {
            return DEFAULT;
        };
        match asked.to_str().map(str::trim).and_then(|v| v.parse().ok()) {
            Some(frames) if frames > 0 => frames,
            _ => {
                diag::warn!(
                    Launch,
                    "{FRAME_LATENCY_ENV}={} is not a frame count; using {DEFAULT}",
                    asked.to_string_lossy(),
                );
                DEFAULT
            }
        }
    })
}
