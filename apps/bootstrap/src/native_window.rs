//! Application-owned winit event loop. Until the remaining ECS consumers are
//! migrated, the window adapter publishes their existing input contracts, and
//! the raw handle is handed to the renderer during startup.
use render_scene::camera_state::{Camera2d, ClearColor};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::native_input as converters;
use bevy::{
    app::PluginsState,
    input::{
        keyboard::KeyboardFocusLost,
        mouse::{MouseButtonInput, MouseMotion, MouseScrollUnit, MouseWheel},
    },
    math::DVec2,
    prelude::*,
    window::{
        CursorEntered, CursorGrabMode, CursorLeft, CursorMoved, CursorOptions, PrimaryWindow,
        WindowBackendScaleFactorChanged, WindowCloseRequested, WindowCreated, WindowFocused,
        WindowMode, WindowResized, WindowScaleFactorChanged,
    },
};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalSize, PhysicalSize},
    event::{DeviceEvent, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{CursorGrabMode as WinitGrab, Fullscreen, Window as WinitWindow, WindowId},
};

fn primary(app: &mut App) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query_filtered::<Entity, With<PrimaryWindow>>()
        .iter(world)
        .next()
}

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
                bevy::tasks::tick_global_task_pools_on_main_thread();
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

pub(crate) fn run(mut app: App) {
    let Some(entity) = primary(&mut app) else {
        finish_plugins(&mut app);
        while app.should_exit().is_none() {
            app.update();
            // Dedicated processing is independent of display refresh.
            std::thread::sleep(Duration::from_millis(1));
        }
        crate::native_render_worker::shutdown(&mut app);
        return;
    };
    let event_loop = EventLoop::new().expect("create native event loop");
    run_window(app, entity, event_loop);
}

fn run_window(app: App, entity: Entity, event_loop: EventLoop<()>) {
    let continuous = crate::run_manifest::enabled();
    let mut runner = NativeWindowRunner {
        app,
        entity,
        window: None,
        settings: None,
        cursor: None,
        continuous,
        focused: true,
        mouse: Vec::new(),
        next_frame: Instant::now(),
        occluded: false,
    };
    event_loop.run_app(&mut runner).expect("native window loop");
}

struct NativeWindowRunner {
    app: App,
    entity: Entity,
    window: Option<Arc<WinitWindow>>,
    settings: Option<WindowSettings>,
    cursor: Option<(CursorGrabMode, bool)>,
    continuous: bool,
    focused: bool,
    mouse: Vec<MouseButton>,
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
    fn message<M: Message>(&mut self, message: M) {
        self.app.world_mut().write_message(message);
    }

    fn create(&mut self, event_loop: &ActiveEventLoop) {
        let Some(description) = self.app.world().get::<Window>(self.entity).cloned() else {
            event_loop.exit();
            return;
        };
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
            .app
            .world()
            .get_resource::<crate::plugins::NativeGpuOwner>()
        {
            let instance = gpu.0.instance.clone();
            let native_window = window.clone();
            self.app.insert_resource(
                render_gpu::NativeSurfaceSource::new(self.entity, move || {
                    instance
                        .create_surface(native_window.clone())
                        .map_err(|error| error.to_string())
                })
                .expect("create native surface"),
            );
        }
        let size = window.inner_size();
        let scale = window.scale_factor();
        if let Some(mut description) = self.app.world_mut().get_mut::<Window>(self.entity) {
            description.resolution.set_scale_factor(scale as f32);
            description
                .resolution
                .set_physical_resolution(size.width, size.height);
            description.focused = window.has_focus();
            self.focused = description.focused;
            self.settings = Some(WindowSettings::from(&description));
        }
        self.window = Some(window);
        self.message(WindowCreated {
            window: self.entity,
        });
        self.resize(size);
        finish_plugins(&mut self.app);
        self.sync_settings();
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        let mut logical = None;
        if let Some(mut window) = self.app.world_mut().get_mut::<Window>(self.entity) {
            window
                .resolution
                .set_physical_resolution(size.width, size.height);
            logical = Some((window.width(), window.height()));
        }
        if let Some(settings) = &mut self.settings {
            settings.size = [size.width, size.height];
        }
        if let Some((width, height)) = logical {
            self.message(WindowResized {
                window: self.entity,
                width,
                height,
            });
        }
    }

    fn focus(&mut self, focused: bool) {
        self.focused = focused;
        if let Some(mut window) = self.app.world_mut().get_mut::<Window>(self.entity) {
            window.focused = focused;
        }
        self.message(WindowFocused {
            window: self.entity,
            focused,
        });
        if !focused {
            self.message(KeyboardFocusLost);
            let pressed = std::mem::take(&mut self.mouse);
            for button in pressed {
                self.message(MouseButtonInput {
                    button,
                    state: bevy::input::ButtonState::Released,
                    window: self.entity,
                });
            }
        }
    }

    fn sync_settings(&mut self) {
        let Some(window) = &self.window else {
            return;
        };
        let Some(description) = self.app.world().get::<Window>(self.entity) else {
            return;
        };
        let next = WindowSettings::from(description);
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
        if let Some(cursor) = self.app.world().get::<CursorOptions>(self.entity) {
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
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if self.app.should_exit().is_some() {
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.pre_present_notify();
        }
        self.app.update();
        self.next_frame = Instant::now() + Duration::from_millis(16);
        self.sync_settings();
        if self.app.should_exit().is_some() {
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
                self.message(WindowCloseRequested {
                    window: self.entity,
                });
                self.frame(event_loop);
            }
            WindowEvent::Destroyed => {
                event_loop.exit();
            }
            WindowEvent::Resized(size) => self.resize(size),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(mut window) = self.app.world_mut().get_mut::<Window>(self.entity) {
                    window.resolution.set_scale_factor(scale_factor as f32);
                }
                self.message(WindowBackendScaleFactorChanged {
                    window: self.entity,
                    scale_factor,
                });
                self.message(WindowScaleFactorChanged {
                    window: self.entity,
                    scale_factor,
                });
                if let Some(size) = self.window.as_ref().map(|window| window.inner_size()) {
                    self.resize(size);
                }
            }
            WindowEvent::Focused(focused) => self.focus(focused),
            WindowEvent::Occluded(occluded) => self.occluded = occluded,
            WindowEvent::CursorEntered { .. } => self.message(CursorEntered {
                window: self.entity,
            }),
            WindowEvent::CursorLeft { .. } => {
                if let Some(mut window) = self.app.world_mut().get_mut::<Window>(self.entity) {
                    window.set_physical_cursor_position(None);
                }
                self.message(CursorLeft {
                    window: self.entity,
                });
            }
            WindowEvent::CursorMoved { position, .. } => {
                let mut message = None;
                if let Some(mut window) = self.app.world_mut().get_mut::<Window>(self.entity) {
                    let old = window.cursor_position();
                    window.set_physical_cursor_position(Some(DVec2::new(position.x, position.y)));
                    if let Some(position) = window.cursor_position() {
                        message = Some(CursorMoved {
                            window: self.entity,
                            position,
                            delta: old.map(|old| position - old),
                        });
                    }
                }
                if let Some(message) = message {
                    self.message(message);
                }
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } => {
                if !is_synthetic {
                    self.message(converters::convert_keyboard_input(&event, self.entity));
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = converters::convert_mouse_button(button);
                let state = converters::convert_element_state(state);
                if state.is_pressed() {
                    if !self.mouse.contains(&button) {
                        self.mouse.push(button);
                    }
                } else {
                    self.mouse.retain(|pressed| *pressed != button);
                }
                self.message(MouseButtonInput {
                    button,
                    state,
                    window: self.entity,
                });
            }
            WindowEvent::MouseWheel { delta, phase, .. } => {
                let (unit, x, y) = match delta {
                    MouseScrollDelta::LineDelta(x, y) => (MouseScrollUnit::Line, x, y),
                    MouseScrollDelta::PixelDelta(p) => {
                        (MouseScrollUnit::Pixel, p.x as f32, p.y as f32)
                    }
                };
                self.message(MouseWheel {
                    unit,
                    x,
                    y,
                    window: self.entity,
                    phase: converters::convert_touch_phase(phase),
                });
            }
            _ => {}
        }
    }
    fn device_event(&mut self, _: &ActiveEventLoop, _: winit::event::DeviceId, event: DeviceEvent) {
        if self.focused
            && let DeviceEvent::MouseMotion { delta } = event
        {
            self.message(MouseMotion {
                delta: Vec2::new(delta.0 as f32, delta.1 as f32),
            });
        }
    }
    fn exiting(&mut self, _: &ActiveEventLoop) {
        crate::native_render_worker::shutdown(&mut self.app);
        // Raw window handles are kept in the app. Drop these while the event
        // loop still owns a valid display connection.
        drop(std::mem::take(&mut self.app));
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
    let mut app = App::new();
    app.add_plugins(crate::plugins::default_plugins_with_quiet_log(
        bevy::window::WindowPlugin {
            primary_window: Some(Window {
                title: "Native window smoke test".into(),
                resolution: (320, 240).into(),
                ..default()
            }),
            ..default()
        },
    ));
    render_gpu::register_native_views(&mut app);
    let timings = app
        .world()
        .resource::<render_gpu::NativeTimingResults>()
        .clone();
    app.insert_resource(ClearColor(Color::srgb(1.0, 0.0, 0.0)));
    let frames = Arc::new(AtomicUsize::new(0));
    let count = frames.clone();
    let presented = Arc::new(AtomicUsize::new(0));
    let render_count = presented.clone();
    app.get_sub_app_mut(frame::render_runtime::NativeRenderApp)
        .expect("render adapter")
        .add_systems(
            frame::render_runtime::NativeRender,
            (move |frames: Res<render_gpu::NativePresentedFrames>| {
                render_count.store(frames.0 as usize, Ordering::SeqCst);
            })
            .after(frame::render_runtime::NativeRenderStage::Render)
            .before(frame::render_runtime::NativeRenderStage::Cleanup),
        );
    let captures = Arc::new(AtomicUsize::new(0));
    let captured = captures.clone();
    app.add_systems(Startup, move |mut commands: Commands| {
        commands.spawn(Camera2d);
        let captured = captured.clone();
        commands.spawn(render_gpu::NativeCaptureRequest::new(move |result| {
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
        }));
    });
    let captured = captures.clone();
    app.add_systems(Update, move |mut exit: MessageWriter<AppExit>| {
        let frame = count.fetch_add(1, Ordering::SeqCst);
        if frame >= 3 && captured.load(Ordering::SeqCst) == 1 {
            exit.write(AppExit::Success);
        } else if frame > 120 {
            exit.write(AppExit::error());
        }
    });
    run(app);
    assert!(frames.load(Ordering::SeqCst) >= 4);
    assert_eq!(
        captures.load(Ordering::SeqCst),
        1,
        "native screenshot delivered"
    );
    assert!(
        presented.load(Ordering::SeqCst) >= 4,
        "four output frames were submitted and presented"
    );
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
