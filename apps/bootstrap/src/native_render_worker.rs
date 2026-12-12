//! Native frame ownership. The window loop owns frame transfer, execution and
//! shutdown explicitly over [`EngineState`].
use frame::render_runtime::ScopeBoundaries;
use render_frontend::composition::RenderTransfer;
use render_gpu::contracts::layers::NativeFrameLayers;
use render_gpu::resources::worker::FrameWorker;

use crate::engine_state::EngineState;

struct RenderBundle {
    transfer: RenderTransfer,
    layers: NativeFrameLayers,
}

impl RenderBundle {
    fn transfer(&mut self, main: &mut EngineState, boundaries: ScopeBoundaries) {
        if let Some(ui_layer) = self.layers.ui.as_mut().and_then(|layer| {
            (&mut **layer as &mut dyn std::any::Any).downcast_mut::<ui::native_ui::NativeUiLayer>()
        }) {
            ui_layer.transfer(
                &main.frame,
                &main.scene,
                &mut main.ui,
                main.session.loading_screen.is_some(),
            );
        }
        self.transfer.transfer(
            &main.frame,
            &mut main.scene,
            &mut main.frontend,
            &main.hud.gpu_frame,
            &mut main.render,
            boundaries,
        );
    }

    fn execute(&mut self) {
        self.transfer.execute(&mut self.layers);
    }
}

struct RenderWorker {
    transport: FrameWorker<RenderBundle>,
}
impl RenderWorker {
    fn receive(&self) -> Option<RenderBundle> {
        futures_lite::future::block_on(self.transport.receive())
    }
    fn update(&self, main: &mut EngineState, boundaries: ScopeBoundaries) {
        let next = {
            let _receive = perf::span!("receive_render_world", "iw4l.render");
            self.receive()
        };
        if let Some(mut render) = next {
            render.transfer(main, boundaries);
            let _dispatch = perf::span!("dispatch_render_world", "iw4l.render");
            if self.transport.dispatch(render).is_err() {
                main.frame.exit.request(1);
            }
        } else {
            main.frame.exit.request(1);
        }
    }
}
impl Drop for RenderWorker {
    fn drop(&mut self) {
        self.transport.close();
        drop(self.receive());
        let _ = self.transport.join();
    }
}

enum RenderOwner {
    Inline(RenderBundle),
    Worker(RenderWorker),
}

#[derive(Default)]
pub(crate) struct NativeFrameLoop {
    render: Option<RenderOwner>,
    started: bool,
    has_runtime: bool,
    has_shell_common: bool,
    custom_update: Option<Box<dyn FnMut(&mut EngineState) + Send + Sync>>,
    clocks: Option<frame::clock::ClockRuntime>,
    input: frame::input::InputRuntime,
    projection: render_frontend::scene::ProjectionRuntime,
    lifecycle: frame::scope::LifecycleRuntime,
    gpu: Option<crate::engine_state::NativeGpuOwner>,
    manifest: crate::run_manifest::ManifestRuntime,
    resolution: render_frontend::composition::ResolutionRuntime,
    products: render_frontend::composition::RenderProductRuntime,
    render_diag: render_frontend::composition::diag::render_frame_diag::RenderDiagRuntime,
    screenshots: render_frontend::composition::diag::capture::CaptureRuntime,
    retirement: session::RetirementRuntime,
    load_tasks: session::LoadTaskRuntime,
    spans: NativeFrameSpans,
    console_tail: console::ConsoleTailRuntime,
    loading_ui: ui::LoadingRuntime,
    window_controls: ui::WindowControlRuntime,
    audio_worker: Option<audio::AudioWorker>,
    audio_submission: audio::AudioSubmissionRuntime,
    overlay_screen: ui::OverlayScreenRuntime,
    menu_strings: ui::MenuStringsRuntime,
    frontend_audio: audio::FrontendAudioRuntime,
    exit: frame::ExitRequests,
}
impl NativeFrameLoop {
    pub fn take(main: &mut EngineState) -> Self {
        let config = main.config;
        let pipelined = config.pipelined_rendering;
        let render = main.render_transfer.take().map(|transfer| {
            let bundle = RenderBundle {
                transfer,
                layers: std::mem::take(&mut main.render_layers),
            };
            if pipelined {
                let transport = FrameWorker::spawn("native GPU worker", bundle, |bundle| {
                    bundle.execute();
                })
                .expect("spawn native GPU worker");
                RenderOwner::Worker(RenderWorker { transport })
            } else {
                RenderOwner::Inline(bundle)
            }
        });
        Self {
            render,
            started: false,
            has_runtime: config.has_runtime,
            has_shell_common: config.has_shell_common,
            custom_update: main.custom_update.take(),
            clocks: None,
            input: Default::default(),
            projection: Default::default(),
            lifecycle: frame::scope::LifecycleRuntime::from_state(main.frame.lifecycle),
            manifest: crate::run_manifest::ManifestRuntime::from_registration(std::mem::take(
                &mut main.manifest_registration,
            )),
            resolution: render_frontend::composition::ResolutionRuntime::new(config.has_runtime),
            products: render_frontend::composition::RenderProductRuntime::new(config.has_runtime),
            render_diag: Default::default(),
            screenshots: render_frontend::composition::diag::capture::CaptureRuntime::new(
                config.has_runtime,
            ),
            retirement: Default::default(),
            load_tasks: Default::default(),
            spans: NativeFrameSpans::new(config.has_runtime),
            console_tail: console::ConsoleTailRuntime::new(config.has_runtime),
            loading_ui: Default::default(),
            window_controls: Default::default(),
            audio_worker: main.audio_worker.take(),
            audio_submission: Default::default(),
            overlay_screen: Default::default(),
            menu_strings: Default::default(),
            frontend_audio: Default::default(),
            exit: main.frame.exit.clone(),
            gpu: main.gpu.take(),
        }
    }

    pub fn exit_requested(&self) -> bool {
        self.exit_code().is_some()
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit.code()
    }

    pub fn request_exit(&self, code: u8) {
        self.exit.request(code);
    }

    pub fn input_event(&mut self, event: frame::input::InputEvent) {
        self.input.push(event);
    }

    pub fn update(&mut self, main: &mut EngineState) {
        let mut boundaries = ScopeBoundaries::default();
        main.frame.lifecycle_events.advance_frame();
        if !self.started {
            boundaries.merge(main.commit_lifecycle(&mut self.lifecycle));
            self.console_tail.initialize(
                &mut main.frame,
                &mut main.net,
                &mut main.session,
                &mut main.console,
            );
            theater::register_command(&mut main.console);
            self.loading_ui
                .prepare(&mut main.scene, &main.session, &main.ui);
            self.projection.publish(&mut main.frame, &mut main.scene);
            self.clocks = Some(frame::clock_bridge::take_clock_runtime(&main.frame));
            self.started = true;
        }
        let clocks = self.clocks.as_mut().expect("native clock owner");
        frame::clock_bridge::update_frame_clocks(&mut main.frame, clocks);
        main.render.deliver_captures();
        self.spans.begin_frame();
        main.advance_all_journals();
        theater::publish_editor_state(
            &main.theater,
            &mut main.frame,
            &mut main.scene,
            &main.replay,
        );
        console::feed_console_keyboard(&mut main.console, &main.frame, &mut self.input);
        frame::input::publish_input(&mut main.frame, &mut self.input);
        self.load_tasks.poll(&mut main.frame, &mut main.session);
        if self.has_runtime {
            crate::frame_schedule::pre_update(main, self.has_shell_common);
        }
        self.menu_strings
            .update(&main.frame, &mut main.session, &main.ui);
        self.frontend_audio.update(
            &main.frame,
            &mut main.audio,
            Some(&main.session.load_runtime),
        );
        self.load_tasks.start(&mut main.frame, &mut main.session);
        let lifecycle = main.commit_lifecycle(&mut self.lifecycle);
        if lifecycle.loading_scope {
            self.load_tasks.cancel(&mut main.frame);
        }
        boundaries.merge(lifecycle);
        self.spans.end_preupdate();
        let has_runtime = self.has_runtime;
        let fast_tick = main.frame.headless
            && main.frame.in_match()
            && main.frame.bot_navigation_ready.0.state == frame::ReadinessState::Ready
            && std::env::var_os("IW4L_FAST_TICK").is_some_and(|v| v != "0" && !v.is_empty());
        if fast_tick {
            main.frame.time_fixed = clocks.fixed;
            main.frame.time = clocks.fixed.sample();
            if has_runtime {
                crate::frame_schedule::fixed_update(main);
            }
            main.frame.messages_ready = true;
        } else {
            let golden_listen = main.frame.role == frame::RuntimeRole::Listen
                && frame::visual_golden::tick_limit().is_some();
            // Loopback receives the first snapshot on the frame after it is sent.
            // Let presentation start at tick one even if another step is already due.
            let awaiting_first_presentation =
                golden_listen && main.net.authority_clock.tick == 1 && !main.net.game_active.get();
            clocks.begin_fixed_steps();
            while !awaiting_first_presentation && clocks.next_fixed_step() {
                main.frame.time_fixed = clocks.fixed;
                main.frame.time = clocks.fixed.sample();
                if has_runtime {
                    crate::frame_schedule::fixed_update(main);
                }
                main.frame.messages_ready = true;
                // Let loopback reconcile and present each tick before the next one.
                if golden_listen {
                    break;
                }
            }
        }
        main.frame.time_fixed = clocks.fixed;
        main.frame.time = clocks.scaled.sample();
        net::authority::runtime::end_fixed_span(&mut main.net);
        if interrupt_requested() {
            self.exit.request(130);
        }
        if self.has_runtime {
            crate::frame_schedule::update(main);
        }
        if let Some(tick) = self.custom_update.as_mut() {
            tick(main);
        }
        self.window_controls.apply(&mut main.frame, &main.ui);
        self.loading_ui.update(
            &main.frame,
            &mut main.scene,
            &mut main.session,
            &mut main.ui,
        );
        self.console_tail.save_settings(&main.frame, &main.console);
        self.render_diag.update(&main.frame, &mut main.render);
        self.screenshots.update(
            &main.frame,
            &main.frontend,
            &mut main.render,
            main.session.loading_screen.is_some(),
            main.net.authority_clock.tick,
        );
        self.retirement.update(&mut main.frame);
        self.resolution
            .update(&main.frame, &mut main.scene, &mut main.render);
        self.spans.begin_postupdate();
        self.projection.publish(&mut main.frame, &mut main.scene);
        #[cfg(feature = "film-capture")]
        render_frontend::presentation_anim::occupancy::capture_film_frame(
            &main.scene,
            &main.net,
            &mut main.anim,
        );
        self.overlay_screen
            .update(&main.frame, &main.net, &mut main.ui);
        self.audio_submission
            .submit(&main.frame, &main.net, &main.audio);
        theater::PreviewCaptureRuntime::update(
            &mut main.theater,
            &main.frame,
            &main.net,
            &mut main.render,
            &main.replay,
            &main.console,
        );
        self.products.update(
            &main.frame,
            &main.scene,
            &main.frontend,
            &main.fx,
            &mut main.render,
            boundaries,
        );
        if self
            .console_tail
            .update(
                &main.frame,
                &mut main.net,
                &main.audio,
                &mut main.session,
                &mut main.console,
                self.exit.code(),
            )
            .is_some()
        {
            self.spans.end_postupdate();
            return;
        }
        session::resolve_scope(
            &mut main.frame,
            &main.net,
            &mut main.audio,
            &mut main.fx,
            &mut main.frontend,
            &mut main.session,
        );
        net::apply_time_scale(&main.frame, &main.net, clocks);
        main.frame.time_virtual = clocks.scaled;
        self.spans.end_postupdate();
        self.manifest.update(main);
        match &mut self.render {
            Some(RenderOwner::Inline(render)) => {
                render.transfer(main, boundaries);
                render.execute();
            }
            Some(RenderOwner::Worker(worker)) => worker.update(main, boundaries),
            None => {}
        }
    }

    /// The surface owner must be released before the native display.
    pub fn shutdown(&mut self, main: &mut EngineState) {
        if self.started {
            let _ = self.console_tail.update(
                &main.frame,
                &mut main.net,
                &main.audio,
                &mut main.session,
                &mut main.console,
                self.exit_code(),
            );
        }
        audio::shutdown_runtime(&mut main.audio);
        drop(self.audio_worker.take());
        drop(self.render.take());
        if let Some(gpu) = &self.gpu {
            let _ = gpu
                .0
                .device
                .poll(render_gpu::resources::wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: Some(std::time::Duration::from_secs(15)),
                });
        }
        main.render.deliver_captures();
        self.screenshots.shutdown(&mut main.render);
        self.load_tasks.cancel(&mut main.frame);
        self.retirement.update(&mut main.frame);
    }
}

use std::sync::atomic::{AtomicBool, Ordering};

static EXIT_REQUESTED: AtomicBool = AtomicBool::new(false);

pub(crate) fn install_interrupt_handler() {
    #[cfg(any(all(unix, not(target_os = "horizon")), windows))]
    {
        static INSTALL: std::sync::Once = std::sync::Once::new();
        INSTALL.call_once(|| {
            if let Err(error) = ctrlc::try_set_handler(|| {
                if EXIT_REQUESTED.swap(true, Ordering::SeqCst) {
                    diag::error!(Launch, "second interrupt; skipping graceful shutdown");
                    std::process::exit(130);
                }
            }) {
                diag::warn!(
                    Launch,
                    "failed to install terminal interrupt handler: {error}"
                );
            }
        });
    }
}

pub(crate) fn interrupt_requested() -> bool {
    EXIT_REQUESTED.load(Ordering::Relaxed)
}

#[derive(Default)]
pub(crate) struct NativeFrameSpans {
    enabled: bool,
}

impl NativeFrameSpans {
    pub fn new(enabled: bool) -> Self {
        Self { enabled }
    }

    pub fn begin_frame(&mut self) {
        if !self.enabled {
            return;
        }
        perf::frames::advance();
        perf::span!("PreUpdate", "iw4l.frame", begin);
    }

    pub fn end_preupdate(&self) {
        if self.enabled {
            perf::span!("PreUpdate", "iw4l.frame", end);
        }
    }

    pub fn begin_postupdate(&self) {
        if self.enabled {
            perf::span!("PostUpdate", "iw4l.frame", begin);
        }
    }

    pub fn end_postupdate(&self) {
        if self.enabled {
            perf::span!("PostUpdate", "iw4l.frame", end);
        }
    }
}
