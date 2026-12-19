use std::sync::OnceLock;

use crate::engine_state::EngineState;
use crate::run_manifest::manifest::{AdapterFacts, RuntimeFacts, WindowFacts};

static FACTS: OnceLock<RuntimeFacts> = OnceLock::new();

static WORKLOAD: OnceLock<(String, Option<String>, String)> = OnceLock::new();

pub(crate) fn workload(zone: &str, demo: Option<&str>, role: &str) {
    let _ = WORKLOAD.set((zone.to_owned(), demo.map(str::to_owned), role.to_owned()));
}

static PIPELINED: OnceLock<bool> = OnceLock::new();

pub(crate) fn scheduling(config: &crate::engine_state::RuntimeConfig) {
    let _ = PIPELINED.set(config.pipelined_rendering);
}

pub(crate) fn snapshot() -> RuntimeFacts {
    let mut facts = match FACTS.get() {
        Some(facts) => facts.clone(),
        None => RuntimeFacts::default(),
    };
    if let Some((zone, demo, role)) = WORKLOAD.get() {
        facts.zone = Some(zone.clone());
        facts.demo = demo.clone();
        facts.role = Some(role.clone());
    }
    facts.compute_threads = frame::workers::compute_threads();
    facts.pools = pools();
    facts
}

fn all_cameras(state: &EngineState) -> Vec<&render_frontend::scene::camera_state::Camera> {
    let mut out = Vec::new();
    if let Some(cam) = state.scene.active_camera.get() {
        out.push(&cam.camera);
    }
    for (_, slot) in state.scene.cameras.overlay_slots() {
        if let Some(slot) = slot {
            out.push(&slot.camera);
        }
    }
    out
}

pub(crate) fn collect(state: &EngineState) {
    if FACTS.get().is_some() {
        return;
    }
    let cameras = all_cameras(state);
    let adapter = state.scene.adapter().map(|adapter| adapter.get_info());
    let device = state.scene.device();
    let windows = state.frame.window.as_ref();
    let facts = RuntimeFacts {
        zone: None,
        demo: None,
        role: None,
        adapter: adapter.map(|adapter| AdapterFacts {
            name: adapter.name.clone(),
            backend: format!("{:?}", adapter.backend),
            device_type: format!("{:?}", adapter.device_type),
            driver: adapter.driver.clone(),
            driver_info: adapter.driver_info.clone(),
            timestamp_queries: device.map(|device| {
                device
                    .features()
                    .contains(render_gpu::resources::wgpu::Features::TIMESTAMP_QUERY)
            }),
        }),
        window: windows
            .map(|runtime| &runtime.window)
            .map(|window| WindowFacts {
                width: window.resolution.physical_width(),
                height: window.resolution.physical_height(),
                scale: f64::from(window.resolution.scale_factor()),
            }),
        render_target: cameras
            .iter()
            .filter_map(|camera| camera.physical_target_size())
            .map(|size| (size.x, size.y))
            .max_by_key(|(width, height)| u64::from(*width) * u64::from(*height)),
        view_extent: cameras
            .iter()
            .filter_map(|camera| camera.physical_viewport_size())
            .map(|size| (size.x, size.y))
            .max_by_key(|(width, height)| u64::from(*width) * u64::from(*height)),
        present_mode: windows
            .map(|runtime| &runtime.window)
            .map(|window| format!("{:?}", window.present_mode)),
        pools: pools(),
        pipelined_rendering: PIPELINED.get().copied(),
        compute_threads: frame::workers::compute_threads(),
        frame_latency_requested: crate::engine_state::frame_latency(),
    };
    let _ = FACTS.set(facts);
}

pub(crate) fn announce(done: &mut bool, state: &EngineState) {
    if *done {
        return;
    }
    let cameras = all_cameras(state);
    let adapter = state.scene.adapter().map(|adapter| adapter.get_info());
    let windows = state.frame.window.as_ref();
    let Some(target) = cameras
        .iter()
        .filter_map(|camera| camera.physical_target_size())
        .max_by_key(|size| u64::from(size.x) * u64::from(size.y))
    else {
        return;
    };
    *done = true;
    let window = windows.map(|runtime| &runtime.window);
    diag::announce_stdout(&format!(
        "runtime: backend={} adapter={:?} window={} target={}x{} present={}",
        adapter
            .as_ref()
            .map_or_else(|| "unknown".to_owned(), |a| format!("{:?}", a.backend)),
        adapter.as_ref().map_or("unknown", |a| a.name.as_str()),
        window.map_or_else(
            || "unknown".to_owned(),
            |w| format!(
                "{}x{}",
                w.resolution.physical_width(),
                w.resolution.physical_height()
            )
        ),
        target.x,
        target.y,
        window.map_or_else(|| "unknown".to_owned(), |w| format!("{:?}", w.present_mode)),
    ));
}

fn pools() -> Vec<(String, usize)> {
    let mut out = Vec::new();
    if let Some(threads) = frame::workers::compute_threads() {
        out.push(("compute".to_owned(), threads));
    }
    if let Some(threads) = frame::workers::io_threads() {
        out.push(("io".to_owned(), threads));
    }
    out.push(("load".to_owned(), assets::session_load::load_workers()));
    out
}
