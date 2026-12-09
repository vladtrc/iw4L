//! Application-owned winit event loop. Until the remaining ECS consumers are
//! migrated, the window adapter publishes their existing input contracts, and
//! the raw handle is handed to the renderer during startup.
use frame::input::{
    InputEvent, KeyboardInput, MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel,
};
use frame::window::{CursorGrabMode, Window, WindowMode, WindowRuntime};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::DVec2;
use glam::prelude::*;
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{DeviceEvent, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{CursorGrabMode as WinitGrab, Fullscreen, Window as WinitWindow, WindowId},
};

use crate::engine_state::EngineState;

pub(crate) fn run(mut main: EngineState) -> i32 {
    crate::native_render_worker::install_interrupt_handler();
    if main.frame.window.is_none() {
        let fast_tick =
            std::env::var_os("IW4L_FAST_TICK").is_some_and(|v| v != "0" && !v.is_empty());
        let mut frames = crate::native_render_worker::NativeFrameLoop::take(&mut main);
        while !frames.exit_requested() {
            frames.update(&mut main);
            if !fast_tick
                || !main.frame.in_match()
                || main.frame.bot_navigation_ready.0.state != frame::ReadinessState::Ready
            {
                // Dedicated processing is independent of display refresh.
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        frames.shutdown(&mut main);
        return frames.exit_code().unwrap_or(0);
    }
    let event_loop = EventLoop::new().expect("create native event loop");
    run_window(main, event_loop)
}

fn run_window(state: EngineState, event_loop: EventLoop<()>) -> i32 {
    let continuous = crate::run_manifest::enabled();
    let runtime = state.frame.window.as_ref().expect("window runtime").clone();
    let mut runner = NativeWindowRunner {
        runtime,
        storage: RuntimeStorage(state),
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

struct RuntimeStorage(EngineState);

impl RuntimeStorage {
    fn state(&self) -> &EngineState {
        &self.0
    }

    fn state_mut(&mut self) -> &mut EngineState {
        &mut self.0
    }

    fn start(&mut self) -> crate::native_render_worker::NativeFrameLoop {
        crate::native_render_worker::NativeFrameLoop::take(&mut self.0)
    }
}

struct NativeWindowRunner {
    storage: RuntimeStorage,
    runtime: WindowRuntime,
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
        if let Some(snapshot) = self.storage.state_mut().frame.window.as_mut()
            && *snapshot != self.runtime
        {
            *snapshot = self.runtime.clone();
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
        if let Some(gpu) = self.storage.state().gpu.as_ref() {
            let instance = gpu.0.instance.clone();
            let native_window = window.clone();
            self.storage.state_mut().render.surface_source = Some(
                render_gpu::NativeSurfaceSource::new(self.runtime.id, move || {
                    instance
                        .create_surface(native_window.clone())
                        .map_err(|error| error.to_string())
                })
                .expect("create native surface"),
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
        if let Some(requested) = self.storage.state().frame.window.as_ref() {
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

    fn uncapped_present(&self) -> bool {
        matches!(
            self.runtime.window.present_mode,
            frame::window::PresentMode::AutoNoVsync
                | frame::window::PresentMode::Immediate
                | frame::window::PresentMode::Mailbox
        )
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.frames.exit_requested() {
            event_loop.exit();
            return;
        }
        if !self.uncapped_present()
            && let Some(window) = &self.window
        {
            window.pre_present_notify();
        }
        let pads = self.controllers.poll().clone();
        self.storage.state_mut().frame.gamepads = pads;
        self.frames.update(self.storage.state_mut());
        let rumble = self.storage.state_mut().frame.rumble_queue.take();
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
                    self.frames.input_event(InputEvent::Keyboard(KeyboardInput {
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
                    .input_event(InputEvent::MouseButton(MouseButtonInput { button, state }));
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (unit, x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (MouseScrollUnit::Line, x, y),
                    MouseScrollDelta::PixelDelta(p) => {
                        (MouseScrollUnit::Pixel, p.x as f32, p.y as f32)
                    }
                };
                self.frames
                    .input_event(InputEvent::MouseWheel(MouseWheel { unit, x, y, phase }));
            }
            _ => {}
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: winit::event::DeviceId, event: DeviceEvent) {
        if self.focused
            && let DeviceEvent::MouseMotion { delta } = event
        {
            self.frames
                .input_event(InputEvent::MouseMotion(MouseMotion {
                    delta: Vec2::new(delta.0 as f32, delta.1 as f32),
                }));
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.frames.request_exit(0);
        self.controllers.stop_all();
        self.frames.shutdown(self.storage.state_mut());
        // Raw window handles are kept in the app. Drop these while the event
        // loop still owns a valid display connection.
        drop(std::mem::take(self.storage.state_mut()));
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
        if self.occluded || (unrestricted && self.uncapped_present()) {
            self.frame(event_loop);
        } else if let Some(window) = &self.window {
            window.request_redraw();
        }
    }
}
