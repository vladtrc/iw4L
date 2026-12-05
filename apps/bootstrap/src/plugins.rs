use audio::AudioPlugin;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bots::BotsPlugin;
use console::ConsolePlugin;
use frame::RuntimeRole;
use frame::window::WindowPlugin;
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
    let (audio_runtime, audio_worker) = audio::AudioRuntime::start(
        role != RuntimeRole::Dedicated && !audio::AudioSilent::active(),
    );
    app.insert_resource(audio_runtime).insert_resource(audio_worker);
    app.add_plugins(UiPlugin)
        .add_plugins(ConsolePlugin)
        .add_plugins(net)
        .add_plugins((BotsPlugin, HudPlugin))
        .add_plugins(AudioPlugin)
        .add_plugins(ReplayPlugin)
        .add_plugins(theater::TheaterPlugin)
        .add_plugins(RenderPlugin)
        .add_plugins(SessionPlugin);
}

pub(crate) fn registration_app() -> App {
    let mut app = App::empty();
    app.init_resource::<frame::ExitRequests>();
    app
}

pub fn assemble_listen_app() -> App {
    let mut app = App::new();
    app.add_plugins(default_plugins_with_quiet_log(WindowPlugin {
        primary_window: None,
        ..Default::default()
    }));
    add_runtime_plugins(&mut app);
    app
}

pub fn default_plugins_with_quiet_log(mut window: WindowPlugin) -> bevy_app::PluginGroupBuilder {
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
    initialize_scheduler_workers();
    let plugins = RuntimePlugins.build().add(window).add(NativeGpuOwner(gpu));
    if pipelined_rendering() {
        plugins.add(crate::native_render_worker::NativeRenderWorkerPlugin)
    } else {
        plugins
    }
}

fn initialize_scheduler_workers() {
    // Keep the remaining schedule executor's thread budget stable while
    // native pools own all asynchronous asset and diagnostic work.
    let total = std::thread::available_parallelism().map_or(1, |n| n.get());
    let reserved = ((total as f32 * 0.25).round() as usize).clamp(1, 4);
    let threads = total.saturating_sub(reserved.saturating_mul(2)).max(1);
    bevy_tasks::ComputeTaskPool::get_or_init(|| {
        bevy_tasks::TaskPoolBuilder::new()
            .num_threads(threads)
            .thread_name("schedule worker".into())
            .build()
    });
}

struct RuntimePlugins;

impl PluginGroup for RuntimePlugins {
    fn build(self) -> bevy_app::PluginGroupBuilder {
        bevy_app::PluginGroupBuilder::start::<Self>()
            .add(bevy_app::PanicHandlerPlugin)
            .add(NativeLogging)
            .add(frame::clock_bridge::NativeClockPlugin)
    }
}

/// One application-owned generation keeps native GPU resources alive across
/// the remaining render adapter's extraction and submission boundary.
#[derive(Resource, Clone)]
pub(crate) struct NativeGpuOwner(pub std::sync::Arc<gpu_core::device::GpuRuntime>);

impl Plugin for NativeGpuOwner {
    fn build(&self, app: &mut App) {
        frame::render_runtime::register_native_render_world(app.world_mut());
        render_scene::register_native_projection(app.world_mut());
        app.insert_resource(self.clone());
        render_scene::publish_native_gpu(app.world_mut(), &self.0);
        if let Some(render) = frame::render_runtime::NativeRenderRegistration::get(app.world_mut()) {
            render.set_gpu(render_scene::NativeGpuHandles::from(self.0.as_ref()));
        }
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

// Registration is temporary; logging itself is independent of the app scheduler.
struct NativeLogging;

impl Plugin for NativeLogging {
    fn build(&self, _app: &mut App) {
        use tracing_subscriber::{EnvFilter, layer::SubscriberExt, util::SubscriberInitExt};

        let defaults = EnvFilter::new("warn,iw4l=info");
        let filter = std::env::var("RUST_LOG")
            .ok()
            .and_then(|value| {
                value.split(',').filter(|s| !s.is_empty()).try_fold(
                    defaults.clone(),
                    |filter, directive| directive.parse().ok().map(|d| filter.add_directive(d)),
                )
            })
            .unwrap_or(defaults);
        let subscriber = tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr));
        #[cfg(feature = "bevy-trace")]
        let (subscriber, guard) = {
            let mut builder = tracing_chrome::ChromeLayerBuilder::new();
            if let Ok(path) = std::env::var("TRACE_CHROME") {
                builder = builder.file(path);
            }
            let (layer, guard) = builder.build();
            (subscriber.with(layer), guard)
        };
        if subscriber.try_init().is_ok() {
            #[cfg(feature = "bevy-trace")]
            _app.insert_non_send(guard);
        }
    }
}
