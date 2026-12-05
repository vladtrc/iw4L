use audio::AudioPlugin;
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

#[derive(Resource, Default, Clone, Copy)]
pub(crate) struct RuntimeConfig {
    pub pipelined_rendering: bool,
    pub has_runtime: bool,
    pub has_shell_common: bool,
}

#[derive(Resource)]
pub(crate) struct CustomUpdateTick(pub Box<dyn FnMut(&mut World) + Send + Sync>);

pub fn add_runtime_plugins(world: &mut World) {
    add_runtime_plugins_with_role(world, RuntimeRole::Listen);
}

pub fn add_runtime_plugins_with_role(world: &mut World, role: RuntimeRole) {
    let net = match role {
        RuntimeRole::Listen => NetPlugin::listen(),
        RuntimeRole::Dedicated => NetPlugin::dedicated(),
        RuntimeRole::Client => NetPlugin::client(),
        RuntimeRole::Replay => NetPlugin::replay(),
    };
    let (audio_runtime, audio_worker) = audio::AudioRuntime::start(
        role != RuntimeRole::Dedicated && !audio::AudioSilent::active(),
    );
    world.insert_resource(audio_runtime);
    world.insert_resource(audio_worker);
    UiPlugin::init(world);
    ConsolePlugin::init(world);
    net.init(world);
    BotsPlugin::init(world);
    HudPlugin::init(world);
    AudioPlugin::init(world);
    ReplayPlugin::init(world);
    theater::TheaterPlugin::init(world);
    RenderPlugin::init(world);
    SessionPlugin::init(world);
    world.init_resource::<RuntimeConfig>();
    world.resource_mut::<RuntimeConfig>().has_runtime = true;
}

pub(crate) fn registration_world() -> World {
    let mut world = World::new();
    world.init_resource::<frame::ExitRequests>();
    world.init_resource::<RuntimeConfig>();
    world
}

pub fn assemble_listen_world() -> World {
    let mut world = registration_world();
    init_default_runtime(
        &mut world,
        WindowPlugin {
            primary_window: None,
        },
    );
    add_runtime_plugins(&mut world);
    world
}

pub fn init_default_runtime(world: &mut World, mut window: WindowPlugin) {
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
    init_logging(world);
    frame::clock_bridge::init_clock(world);
    window.init(world);
    let gpu_owner = NativeGpuOwner(gpu);
    gpu_owner.init(world);
    world.init_resource::<RuntimeConfig>();
    world.resource_mut::<RuntimeConfig>().pipelined_rendering = pipelined_rendering();
}

/// One application-owned generation keeps native GPU resources alive across
/// the remaining render adapter's extraction and submission boundary.
#[derive(Resource, Clone)]
pub(crate) struct NativeGpuOwner(pub std::sync::Arc<gpu_core::device::GpuRuntime>);

impl NativeGpuOwner {
    fn init(&self, world: &mut World) {
        frame::render_runtime::register_native_render_world(world);
        render_scene::register_native_projection(world);
        world.insert_resource(self.clone());
        render_scene::publish_native_gpu(world, &self.0);
        if let Some(render) = frame::render_runtime::NativeRenderRegistration::get(world) {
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

fn init_logging(_world: &mut World) {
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
        _world.insert_non_send_resource(guard);
    }
}
