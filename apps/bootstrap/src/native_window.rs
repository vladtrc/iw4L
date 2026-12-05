//! Application-owned winit event loop. Until the remaining ECS consumers are
//! migrated, the window adapter publishes their existing input contracts, and
//! the raw handle is handed to the renderer during startup.
use frame::input::{
    InputEvent, KeyboardInputValue, MouseButtonInputValue, MouseMotionValue, MouseScrollUnit,
    MouseWheelValue,
};
use frame::window::{
    CursorGrabMode, Window, WindowMode, WindowPlugin, WindowRuntime, WindowRuntimeValue,
};
use gpu_core::colour::Rgba;
use render_scene::camera_state::{Camera2d, ClearColor};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy_app::PluginsState;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use glam::DVec2;
use glam::prelude::*;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{DeviceEvent, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{CursorGrabMode as WinitGrab, Fullscreen, Window as WinitWindow, WindowId},
};

fn finish_plugins(app: &mut App) {
    loop {
        match app.plugins_state() {
            PluginsState::Cleaned => return,
            PluginsState::Finished => {
                app.cleanup();
                return;
            }
            PluginsState::Ready => {
                app.finish();
                app.cleanup();
                return;
            }
            PluginsState::Adding => {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

pub(crate) fn run(mut app: App) -> i32 {
    crate::native_exit::install();
    if !app.world().contains_resource::<WindowRuntime>() {
        finish_plugins(&mut app);
        let mut frames = crate::native_render_worker::NativeFrameLoop::take(&mut app);
        let mut main = std::mem::take(app.world_mut());
        drop(app);
        while !frames.exit_requested() {
            frames.update(&mut main);
            // Dedicated processing is independent of display refresh.
            std::thread::sleep(Duration::from_millis(1));
        }
        frames.shutdown(&mut main);
        return frames.exit_code().unwrap_or(0);
    }
    let event_loop = EventLoop::new().expect("create native event loop");
    run_window(app, event_loop)
}

fn run_window(app: App, event_loop: EventLoop<()>) -> i32 {
    let continuous = crate::run_manifest::enabled();
    let runtime = app.world().resource::<WindowRuntime>().value.clone();
    let mut runner = NativeWindowRunner {
        runtime,
        storage: RuntimeStorage::Registration(app),
        frames: Default::default(),
        window: None,
        controllers: crate::native_controllers::NativeControllers::new(),
        settings: None,
        cursor: None,
        continuous,
        focused: true,
        next_frame: Instant::now(),
        occluded: false,
    };
    event_loop.run_app(&mut runner).expect("native window loop");
    runner.frames.exit_code().unwrap_or(0)
}

enum RuntimeStorage {
    Registration(App),
    Running(World),
}

impl RuntimeStorage {
    fn world(&self) -> &World {
        match self {
            Self::Registration(app) => app.world(),
            Self::Running(world) => world,
        }
    }

    fn world_mut(&mut self) -> &mut World {
        match self {
            Self::Registration(app) => app.world_mut(),
            Self::Running(world) => world,
        }
    }

    fn start(&mut self) -> crate::native_render_worker::NativeFrameLoop {
        let Self::Registration(app) = self else {
            panic!("runtime already started");
        };
        finish_plugins(app);
        let frames = crate::native_render_worker::NativeFrameLoop::take(app);
        let world = std::mem::take(app.world_mut());
        *self = Self::Running(world);
        frames
    }
}

struct NativeWindowRunner {
    storage: RuntimeStorage,
    runtime: WindowRuntimeValue,
    frames: crate::native_render_worker::NativeFrameLoop,
    window: Option<Arc<WinitWindow>>,
    controllers: crate::native_controllers::NativeControllers,
    settings: Option<WindowSettings>,
    cursor: Option<(CursorGrabMode, bool)>,
    continuous: bool,
    focused: bool,
    next_frame: Instant,
    occluded: bool,
}

#[derive(Clone, PartialEq)]
struct WindowSettings {
    title: String,
    mode: WindowMode,
    size: [u32; 2],
    resizable: bool,
    visible: bool,
}

impl WindowSettings {
    fn from(window: &Window) -> Self {
        Self {
            title: window.title.clone(),
            mode: window.mode,
            size: [window.physical_width(), window.physical_height()],
            resizable: window.resizable,
            visible: window.visible,
        }
    }
}

impl NativeWindowRunner {
    fn publish_window(&mut self) {
        let mut snapshot = self.storage.world_mut().resource_mut::<WindowRuntime>();
        if snapshot.value != self.runtime {
            snapshot.value = self.runtime.clone();
        }
    }

    fn create(&mut self, event_loop: &ActiveEventLoop) {
        let description = &self.runtime.window;
        let attrs = WinitWindow::default_attributes()
            .with_title(&description.title)
            .with_inner_size(LogicalSize::new(description.width(), description.height()))
            .with_resizable(description.resizable)
            .with_decorations(description.decorations)
            .with_transparent(description.transparent)
            .with_visible(description.visible)
            .with_active(description.focused)
            .with_fullscreen(
                (description.mode != WindowMode::Windowed).then_some(Fullscreen::Borderless(None)),
            );
        let window = Arc::new(
            event_loop
                .create_window(attrs)
                .expect("create native window"),
        );
        if let Some(gpu) = self
            .storage
            .world()
            .get_resource::<crate::plugins::NativeGpuOwner>()
        {
            let instance = gpu.0.instance.clone();
            let native_window = window.clone();
            self.storage.world_mut().insert_resource(
                render::native_adapter::NativeSurfaceSource::new(
                    render_gpu::NativeSurfaceSource::new(self.runtime.id, move || {
                        instance
                            .create_surface(native_window.clone())
                            .map_err(|error| error.to_string())
                    })
                    .expect("create native surface"),
                ),
            );
        }
        let size = window.inner_size();
        let scale = window.scale_factor();
        let description = &mut self.runtime.window;
        description.resolution.set_scale_factor(scale as f32);
        description
            .resolution
            .set_physical_resolution(size.width, size.height);
        description.focused = window.has_focus();
        self.focused = description.focused;
        self.settings = Some(WindowSettings::from(description));
        self.window = Some(window);
        self.resize(size);
        self.frames = self.storage.start();
        self.sync_settings();
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        self.runtime
            .window
            .resolution
            .set_physical_resolution(size.width, size.height);
        self.publish_window();
        if let Some(settings) = &mut self.settings {
            settings.size = [size.width, size.height];
        }
    }

    fn focus(&mut self, focused: bool) {
        self.focused = focused;
        self.runtime.window.focused = focused;
        self.publish_window();
        self.frames.input_event(InputEvent::Focus(focused));
    }

    fn sync_settings(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        if let Some(requested) = self.storage.world().get_resource::<WindowRuntime>() {
            self.runtime.apply_controls(requested);
        }
        let next = WindowSettings::from(&self.runtime.window);
        let old = self.settings.as_ref();
        if old.is_none_or(|old| old.title != next.title) {
            window.set_title(&next.title);
        }
        if old.is_none_or(|old| old.mode != next.mode) {
            window.set_fullscreen(
                (next.mode != WindowMode::Windowed)
                    .then_some(Fullscreen::Borderless(window.current_monitor())),
            );
        }
        let mut immediate_size = None;
        if next.mode == WindowMode::Windowed
            && old.is_none_or(|old| old.size != next.size || old.mode != next.mode)
        {
            immediate_size =
                window.request_inner_size(PhysicalSize::new(next.size[0], next.size[1]));
        }
        if old.is_none_or(|old| old.resizable != next.resizable) {
            window.set_resizable(next.resizable);
        }
        if old.is_none_or(|old| old.visible != next.visible) {
            window.set_visible(next.visible);
        }
        self.settings = Some(next);
        {
            let cursor = &self.runtime.cursor;
            let desired = (cursor.grab_mode, cursor.visible);
            if self.cursor != Some(desired) {
                let mode = match desired.0 {
                    CursorGrabMode::None => WinitGrab::None,
                    CursorGrabMode::Locked => WinitGrab::Locked,
                    CursorGrabMode::Confined => WinitGrab::Confined,
                };
                if window.set_cursor_grab(mode).is_err() && mode == WinitGrab::Locked {
                    let _ = window.set_cursor_grab(WinitGrab::Confined);
                }
                window.set_cursor_visible(desired.1);
                self.cursor = Some(desired);
            }
        }
        if let Some(size) = immediate_size {
            self.resize(size);
        } else {
            self.publish_window();
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.frames.exit_requested() {
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.pre_present_notify();
        }
        let pads = self.controllers.poll().clone();
        self.storage
            .world_mut()
            .resource_mut::<frame::controller::Gamepads>()
            .value = pads;
        self.frames.update(self.storage.world_mut());
        let rumble = self
            .storage
            .world_mut()
            .resource_mut::<frame::controller::RumbleQueue>()
            .take();
        self.controllers.flush_rumble(rumble);
        self.next_frame = Instant::now() + Duration::from_millis(16);
        self.sync_settings();
        if self.frames.exit_requested() {
            event_loop.exit();
        }
    }
}

impl ApplicationHandler for NativeWindowRunner {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_none() {
            self.create(event_loop);
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.window.as_ref().is_none_or(|window| window.id() != id) {
            return;
        }
        match event {
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::CloseRequested => {
                self.frames.request_exit(0);
                event_loop.exit();
            }
            WindowEvent::Destroyed => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                self.runtime
                    .window
                    .resolution
                    .set_scale_factor(scale_factor as f32);
                if let Some(size) = self.window.as_ref().map(|window| window.inner_size()) {
                    self.resize(size);
                }
            }
            WindowEvent::Focused(focused) => self.focus(focused),
            WindowEvent::Occluded(occluded) => self.occluded = occluded,
            WindowEvent::CursorEntered { .. } => self.frames.input_event(InputEvent::CursorEntered),
            WindowEvent::CursorLeft { .. } => {
                self.runtime.window.set_physical_cursor_position(None);
                self.publish_window();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.runtime
                    .window
                    .set_physical_cursor_position(Some(DVec2::new(position.x, position.y)));
                self.publish_window();
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                if !is_synthetic {
                    self.frames
                        .input_event(InputEvent::Keyboard(KeyboardInputValue {
                            key_code: match event.physical_key {
                                winit::keyboard::PhysicalKey::Code(code) => Some(code),
                                winit::keyboard::PhysicalKey::Unidentified(_) => None,
                            },
                            logical_key: event.logical_key,
                            state: event.state,
                            text: event.text.map(|text| text.to_string()),
                            repeat: event.repeat,
                        }));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                self.frames
                    .input_event(InputEvent::MouseButton(MouseButtonInputValue {
                        button,
                        state,
                    }));
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (unit, x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (MouseScrollUnit::Line, x, y),
                    MouseScrollDelta::PixelDelta(p) => {
                        (MouseScrollUnit::Pixel, p.x as f32, p.y as f32)
                    }
                };
                self.frames
                    .input_event(InputEvent::MouseWheel(MouseWheelValue {
                        unit,
                        x,
                        y,
                        phase,
                    }));
            }
            _ => {}
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: winit::event::DeviceId, event: DeviceEvent) {
        if self.focused
            && let DeviceEvent::MouseMotion { delta } = event
        {
            self.frames
                .input_event(InputEvent::MouseMotion(MouseMotionValue {
                    delta: Vec2::new(delta.0 as f32, delta.1 as f32),
                }));
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.frames.request_exit(0);
        self.controllers.stop_all();
        self.frames.shutdown(self.storage.world_mut());
        // Raw window handles are kept in the app. Drop these while the event
        // loop still owns a valid display connection.
        drop(std::mem::take(self.storage.world_mut()));
        self.window.take();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if event_loop.exiting() {
            return;
        }
        let unrestricted = self.continuous || self.focused && !self.occluded;
        let due = Instant::now() >= self.next_frame;
        if unrestricted {
            event_loop.set_control_flow(ControlFlow::Poll);
        } else {
            event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame));
        }
        if !unrestricted && !due {
            return;
        }
        if self.occluded {
            self.frame(event_loop);
        } else if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}

/// Smoke workload for the standalone main-thread integration test. It has
/// no game assets, networking, or simulation.
pub fn smoke_native_window() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let mut app = crate::plugins::registration_app();
    app.add_plugins(crate::plugins::default_plugins_with_quiet_log(
        WindowPlugin {
            primary_window: Some(Window {
                title: "Native window smoke test".into(),
                resolution: (320, 240).into(),
                ..Default::default()
            }),
            ..Default::default()
        },
    ));
    render::native_adapter::register_native_views(app.world_mut());
    let timings = app
        .world()
        .resource::<render::native_adapter::NativeTimingResults>()
        .clone();
    app.insert_resource(ClearColor(Rgba::srgb(1.0, 0.0, 0.0)));
    let frames = Arc::new(AtomicUsize::new(0));
    let count = frames.clone();
    let presented = app
        .world()
        .resource::<render::native_adapter::NativePresentedFrames>()
        .clone();
    struct MarkPass<const N: u8>(Arc<std::sync::Mutex<Vec<u8>>>);
    impl<const N: u8> render_gpu::NativeScenePass for MarkPass<N> {
        fn record(
            &mut self,
            _: &mut render_gpu::NativeRenderShared,
            _: frame::render_runtime::NativeViewId,
            _: &frame::render_runtime::FrameCamera,
            _: &mut render_scene::NativeRenderContext,
            _: &render_scene::NativeGpuHandles,
        ) {
            self.0.lock().unwrap().push(N);
        }
    }
    struct MarkLayer<const N: u8>(Arc<std::sync::Mutex<Vec<u8>>>);
    impl<const N: u8> frame::render_runtime::NativeFrameLayer for MarkLayer<N> {
        fn record(
            &mut self,
            _: frame::render_runtime::NativeLayerFrame<'_>,
        ) -> Option<gpu_core::wgpu::CommandEncoder> {
            self.0.lock().unwrap().push(N);
            None
        }
    }
    let trace = Arc::new(std::sync::Mutex::new(Vec::new()));
    render::native_adapter::set_native_scene_passes(
        app.world_mut(),
        render_gpu::NativeScenePasses {
            scene: Some(Box::new(MarkPass::<0>(trace.clone()))),
            geometry_diagnostic: Some(Box::new(MarkPass::<1>(trace.clone()))),
            sun: Some(Box::new(MarkPass::<2>(trace.clone()))),
            effects: Some(Box::new(MarkPass::<3>(trace.clone()))),
            hud: Some(Box::new(MarkPass::<4>(trace.clone()))),
        },
    );
    frame::render_runtime::NativeRenderRegistration::get(app.world_mut())
        .expect("render owner")
        .set_static_layers(frame::render_runtime::NativeFrameLayers {
            ui: Some(Box::new(MarkLayer::<5>(trace.clone()))),
            scaled_background: Some(Box::new(MarkLayer::<6>(trace.clone()))),
        });
    let captures = Arc::new(AtomicUsize::new(0));
    let captured = captures.clone();
    {
        use render_scene::camera_state::{Camera, Camera3d};
        app.world_mut().spawn((
            Camera3d::default(),
            Camera(render_scene::camera_state::CameraState {
                order: -1,
                ..Default::default()
            }),
        ));
        app.world_mut().spawn(Camera2d);
        app.world()
            .resource::<render::NativeCaptureRequests>()
            .enqueue(move |result| {
                let frame = result.expect("native capture readback");
                assert!(frame.width > 0 && frame.height > 0);
                assert_eq!(
                    frame.pixels.len(),
                    frame.width as usize * frame.height as usize * 4
                );
                assert!(
                    frame
                        .pixels
                        .chunks_exact(4)
                        .all(|pixel| pixel == [255, 0, 0, 255]),
                    "rendered red frame"
                );
                captured.fetch_add(1, Ordering::SeqCst);
            });
    }
    let captured = captures.clone();
    app.add_systems(Update, move |exit: Res<frame::ExitRequests>| {
        let frame = count.fetch_add(1, Ordering::SeqCst);
        if frame >= 3 && captured.load(Ordering::SeqCst) == 1 {
            exit.request(0);
        } else if frame > 120 {
            exit.request(1);
        }
    });
    assert_eq!(run(app), 0);
    assert!(frames.load(Ordering::SeqCst) >= 4);
    assert_eq!(
        captures.load(Ordering::SeqCst),
        1,
        "native screenshot delivered"
    );
    assert!(
        presented.count() >= 4,
        "four output frames were submitted and presented"
    );
    let trace = trace.lock().unwrap();
    assert!(trace.len() >= 4 * 8, "both native views executed");
    assert!(
        trace
            .chunks_exact(8)
            .all(|frame| frame == [0, 1, 2, 3, 4, 5, 6, 5])
    );
    assert_eq!(trace.len() % 8, 0);
    let batch = timings.latest().expect("native timing batch delivered");
    assert!(
        batch
            .spans
            .iter()
            .any(|span| span.label == "native_view_clear")
    );
    assert!(
        batch
            .spans
            .iter()
            .any(|span| span.label == "native_view_present")
    );
}
