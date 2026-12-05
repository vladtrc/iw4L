use frame::RuntimeRole;
use frame::window::{WindowPlugin, WindowRuntime};

use crate::engine_state::EngineState;

#[derive(Default, Clone, Copy)]
pub(crate) struct RuntimeConfig {
    pub pipelined_rendering: bool,
    pub has_runtime: bool,
    pub has_shell_common: bool,
}

pub fn add_runtime_plugins(state: &mut EngineState) {
    add_runtime_plugins_with_role(state, RuntimeRole::Listen);
}

pub fn add_runtime_plugins_with_role(state: &mut EngineState, role: RuntimeRole) {
    state.frame.role = role;
    let master_intent = state.net.master_launch_intent.clone();
    state.net = net::NetState::new(role, master_intent);
    let (audio_runtime, audio_worker) = audio::AudioRuntime::start(
        role != RuntimeRole::Dedicated && !audio::AudioSilent::active(),
    );
    state.audio.runtime = Some(audio_runtime);
    state.audio_worker = Some(audio_worker);
    state.config.has_runtime = true;
}

pub fn assemble_listen_engine() -> EngineState {
    let mut state = EngineState::new();
    init_default_runtime(
        &mut state,
        WindowPlugin {
            primary_window: None,
        },
    );
    add_runtime_plugins(&mut state);
    state
}

pub fn init_default_runtime(state: &mut EngineState, mut window: WindowPlugin) {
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
    init_logging();
    if let Some(primary) = window.primary_window {
        state.frame.window = Some(WindowRuntime::wrap(
            frame::window::WindowRuntimeValue::primary(primary),
        ));
    }
    let gpu_owner = NativeGpuOwner(gpu);
    state.scene.set_gpu(&gpu_owner.0);
    if let Some(transfer) = state.render_transfer.as_mut() {
        transfer.initialize(render_scene::NativeGpuHandles::from(gpu_owner.0.as_ref()));
    }
    state.gpu = Some(gpu_owner);
    state.config.pipelined_rendering = pipelined_rendering();
}

/// One application-owned generation keeps native GPU resources alive across
/// extraction and submission.
#[derive(Clone)]
pub(crate) struct NativeGpuOwner(pub std::sync::Arc<gpu_core::device::GpuRuntime>);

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

fn init_logging() {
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
    let _ = subscriber.try_init();
}
