use frame::window::WindowRuntime;
use render_scene::{ActiveSceneCamera, NativeAdapterInfo, NativeDevice, SceneCameras};
use std::sync::OnceLock;

use bevy_ecs::prelude::*;

use crate::run_manifest::manifest::{AdapterFacts, RuntimeFacts, WindowFacts};

static FACTS: OnceLock<RuntimeFacts> = OnceLock::new();

static WORKLOAD: OnceLock<(String, Option<String>, String)> = OnceLock::new();

pub(crate) fn workload(zone: &str, demo: Option<&str>, role: &str) {
    let _ = WORKLOAD.set((zone.to_owned(), demo.map(str::to_owned), role.to_owned()));
}

static PIPELINED: OnceLock<bool> = OnceLock::new();

pub(crate) fn scheduling(world: &World) {
    let pipelined = world
        .get_resource::<crate::plugins::RuntimeConfig>()
        .is_some_and(|c| c.pipelined_rendering);
    let _ = PIPELINED.set(pipelined);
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

fn all_cameras(world: &World) -> Vec<&render_scene::camera_state::Camera> {
    let mut out = Vec::new();
    if let Some(active) = world.get_resource::<ActiveSceneCamera>()
        && let Some(cam) = active.get()
    {
        out.push(&cam.camera);
    }
    if let Some(cameras) = world.get_resource::<SceneCameras>() {
        for (_, slot) in cameras.overlay_slots() {
            if let Some(slot) = slot {
                out.push(&slot.camera);
            }
        }
    }
    out
}

pub(crate) fn collect(world: &mut World) {
    if FACTS.get().is_some() {
        return;
    }
    let cameras = all_cameras(world);
    let adapter = world.get_resource::<NativeAdapterInfo>();
    let device = world.get_resource::<NativeDevice>();
    let windows = world.get_resource::<WindowRuntime>();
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
                    .contains(gpu_core::wgpu::Features::TIMESTAMP_QUERY)
            }),
        }),
        window: windows
            .as_deref()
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
            .as_deref()
            .map(|runtime| &runtime.window)
            .map(|window| format!("{:?}", window.present_mode)),
        pools: pools(),
        pipelined_rendering: PIPELINED.get().copied(),
        compute_threads: frame::workers::compute_threads(),
        bevy_tracing: cfg!(feature = "bevy-trace"),
        frame_latency_requested: crate::plugins::frame_latency(),
    };
    let _ = FACTS.set(facts);
}

pub(crate) fn announce(done: &mut bool, world: &mut World) {
    if *done {
        return;
    }
    let cameras = all_cameras(world);
    let adapter = world.get_resource::<NativeAdapterInfo>();
    let windows = world.get_resource::<WindowRuntime>();
    let Some(target) = cameras
        .iter()
        .filter_map(|camera| camera.physical_target_size())
        .max_by_key(|size| u64::from(size.x) * u64::from(size.y))
    else {
        return;
    };
    *done = true;
    let window = windows.as_deref().map(|runtime| &runtime.window);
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
