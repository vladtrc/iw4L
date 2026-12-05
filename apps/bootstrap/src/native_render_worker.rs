//! Native frame ownership. The window loop takes the startup registration
//! storage and owns frame transfer, execution and shutdown explicitly.
use bevy_ecs::prelude::*;
use frame::render_runtime::{NativeRenderRegistration, RenderRuntime, ScopeBoundaries};
use gpu_core::worker::FrameWorker;

struct RenderWorker {
    transport: FrameWorker<RenderRuntime>,
}
impl RenderWorker {
    fn receive(&self) -> Option<RenderRuntime> {
        futures_lite::future::block_on(self.transport.receive())
    }
    fn update(&self, main: &mut World, boundaries: ScopeBoundaries) {
        let next = {
            let _receive = perf::span!("receive_render_world", "iw4l.render");
            self.receive()
        };
        if let Some(mut render) = next {
            render.transfer(main, boundaries);
            let _dispatch = perf::span!("dispatch_render_world", "iw4l.render");
            if self.transport.dispatch(render).is_err() {
                main.resource::<frame::ExitRequests>().request(1);
            }
        } else {
            main.resource::<frame::ExitRequests>().request(1);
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
    Inline(RenderRuntime),
    Worker(RenderWorker),
}

#[derive(Default)]
pub(crate) struct NativeFrameLoop {
    render: Option<RenderOwner>,
    started: bool,
    has_runtime: bool,
    has_shell_common: bool,
    custom_update: Option<Box<dyn FnMut(&mut World) + Send + Sync>>,
    clocks: Option<frame::clock::ClockRuntime>,
    input: frame::input::InputRuntime,
    projection: render_scene::ProjectionRuntime,
    lifecycle: frame::scope::LifecycleRuntime,
    captures: render::native_adapter::NativeCaptureDelivery,
    gpu: Option<crate::plugins::NativeGpuOwner>,
    manifest: crate::run_manifest::ManifestRuntime,
    resolution: render::ResolutionRuntime,
    products: render::RenderProductRuntime,
    render_diag: render::diag::render_frame_diag::RenderDiagRuntime,
    screenshots: render::diag::capture::CaptureRuntime,
    retirement: session::RetirementRuntime,
    load_tasks: session::LoadTaskRuntime,
    spans: crate::native_frame_spans::NativeFrameSpans,
    messages: crate::native_messages::NativeMessageRuntime,
    console_tail: console::ConsoleTailRuntime,
    loading_ui: ui::LoadingRuntime,
    window_controls: ui::WindowControlRuntime,
    audio_worker: Option<audio::AudioWorker>,
    audio_submission: audio::AudioSubmissionRuntime,
    probe_census: render_frontend::ProbeCensusRuntime,
    preview_capture: theater::PreviewCaptureRuntime,
    overlay_screen: ui::OverlayScreenRuntime,
    menu_strings: ui::MenuStringsRuntime,
    frontend_audio: audio::FrontendAudioRuntime,
    exit: frame::ExitRequests,
}
impl NativeFrameLoop {
    pub fn take(world: &mut World) -> Self {
        let config = world
            .get_resource::<crate::plugins::RuntimeConfig>()
            .copied()
            .unwrap_or_default();
        let pipelined = config.pipelined_rendering;
        let render = NativeRenderRegistration::take(world).map(|render| {
            if pipelined {
                let transport = FrameWorker::spawn("native GPU worker", render, |render| {
                    render.execute();
                })
                .expect("spawn native GPU worker");
                RenderOwner::Worker(RenderWorker { transport })
            } else {
                RenderOwner::Inline(render)
            }
        });
        Self {
            render,
            started: false,
            has_runtime: config.has_runtime,
            has_shell_common: config.has_shell_common,
            custom_update: world
                .remove_resource::<crate::plugins::CustomUpdateTick>()
                .map(|t| t.0),
            clocks: None,
            input: Default::default(),
            projection: Default::default(),
            lifecycle: frame::scope::LifecycleRuntime::take(world),
            captures: render::native_adapter::NativeCaptureDelivery::take(world),
            manifest: crate::run_manifest::ManifestRuntime::take(world),
            resolution: render::ResolutionRuntime::take(world),
            products: render::RenderProductRuntime::take(world),
            render_diag: render::diag::render_frame_diag::RenderDiagRuntime::take(world),
            screenshots: render::diag::capture::CaptureRuntime::take(world),
            retirement: Default::default(),
            load_tasks: Default::default(),
            spans: crate::native_frame_spans::NativeFrameSpans::new(config.has_runtime),
            messages: crate::native_messages::NativeMessageRuntime::take(world),
            console_tail: console::ConsoleTailRuntime::new(config.has_runtime),
            loading_ui: Default::default(),
            window_controls: Default::default(),
            audio_worker: world.remove_resource::<audio::AudioWorker>(),
            audio_submission: Default::default(),
            probe_census: Default::default(),
            preview_capture: Default::default(),
            overlay_screen: Default::default(),
            menu_strings: Default::default(),
            frontend_audio: Default::default(),
            exit: world.resource::<frame::ExitRequests>().clone(),
            gpu: world.remove_resource::<crate::plugins::NativeGpuOwner>(),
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

    pub fn update(&mut self, main: &mut World) {
        let mut boundaries = ScopeBoundaries::default();
        frame::advance_ui_queues(main);
        if let Some(mut events) = main.get_resource_mut::<frame::LifecycleEvents>() {
            events.advance_frame();
        }
        if !self.started {
            boundaries.merge(self.lifecycle.commit(main));
            self.console_tail.initialize(main);
            theater::register_command(main);
            self.loading_ui.prepare(main);
            self.projection.publish(main);
            self.clocks = Some(frame::clock_bridge::take_clock_runtime(main));
            self.started = true;
        }
        let clocks = self.clocks.as_mut().expect("native clock owner");
        frame::clock_bridge::update_frame_clocks(main, clocks);
        self.captures.deliver(main);
        self.spans.begin_frame();
        self.messages.advance(main);
        theater::publish_editor_state(main);
        console::feed_console_keyboard(main, &mut self.input);
        frame::input::publish_input(main, &mut self.input);
        self.load_tasks.poll(main);
        if self.has_runtime {
            crate::frame_schedule::pre_update(main, self.has_shell_common);
        }
        self.menu_strings.update(main);
        self.frontend_audio.update(main);
        self.load_tasks.start(main);
        let lifecycle = self.lifecycle.commit(main);
        if lifecycle.loading_scope {
            self.load_tasks.cancel(main);
        }
        boundaries.merge(lifecycle);
        self.spans.end_preupdate();
        let has_runtime = self.has_runtime;
        frame::clock_bridge::run_fixed_steps(main, clocks, |world| {
            if has_runtime {
                crate::frame_schedule::fixed_update(world);
            }
        });
        net::authority::runtime::end_fixed_span(main);
        if crate::native_exit::requested() {
            self.exit.request(130);
        }
        if self.has_runtime {
            crate::frame_schedule::update(main);
        }
        if let Some(tick) = self.custom_update.as_mut() {
            tick(main);
        }
        self.window_controls.apply(main);
        self.loading_ui.update(main);
        self.console_tail.save_settings(main);
        self.render_diag.update(main);
        self.screenshots.update(main);
        self.retirement.update(main);
        self.resolution.update(main);
        self.spans.begin_postupdate();
        self.projection.publish(main);
        render::capture_film_frame(main);
        self.overlay_screen.update(main);
        self.audio_submission.submit(main);
        self.probe_census.update(main);
        self.preview_capture.update(main);
        self.products.update(main, boundaries);
        if self.console_tail.update(main, self.exit.code()).is_some() {
            self.spans.end_postupdate();
            return;
        }
        session::resolve_scope(main);
        if main.contains_resource::<frame::clock::Time<frame::clock::Virtual>>() {
            net::apply_time_scale(main, clocks);
            main.resource_mut::<frame::clock::Time<frame::clock::Virtual>>()
                .value = clocks.scaled;
        }
        self.spans.end_postupdate();
        frame::scope::verify_registry(main);
        self.manifest.update(main);
        match &mut self.render {
            Some(RenderOwner::Inline(render)) => {
                render.transfer(main, boundaries);
                render.execute();
            }
            Some(RenderOwner::Worker(worker)) => worker.update(main, boundaries),
            None => {}
        }
        // As before, extraction observes the application frame before its
        // change trackers are advanced.
        main.clear_trackers();
    }

    /// The surface owner must be released before the native display.
    pub fn shutdown(&mut self, main: &mut World) {
        if self.started {
            let _ = self.console_tail.update(main, self.exit_code());
        }
        audio::shutdown_runtime(main);
        drop(self.audio_worker.take());
        drop(self.render.take());
        if let Some(gpu) = &self.gpu {
            let _ = gpu.0.device.poll(gpu_core::wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            });
        }
        self.captures.deliver(main);
        self.screenshots.shutdown(main);
        self.load_tasks.cancel(main);
        self.retirement.update(main);
    }
}
