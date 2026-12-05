//! Native frame ownership. The window loop takes the startup registration
//! storage and owns frame transfer, execution and shutdown explicitly.
use bevy_app::prelude::*;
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

/// Configuration marker consumed when the host takes ownership of the frame.
pub(crate) struct NativeRenderWorkerPlugin;
impl Plugin for NativeRenderWorkerPlugin {
    fn build(&self, _: &mut App) {}
}

enum RenderOwner {
    Inline(RenderRuntime),
    Worker(RenderWorker),
}

#[derive(Default)]
pub(crate) struct NativeFrameLoop {
    render: Option<RenderOwner>,
    started: bool,
    clocks: Option<frame::clock::ClockRuntime>,
    poses: frame::pose_bridge::PoseRuntime,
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
    pub fn take(app: &mut App) -> Self {
        let pipelined = app.is_plugin_added::<NativeRenderWorkerPlugin>();
        let render = NativeRenderRegistration::take(app.world_mut()).map(|render| {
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
            clocks: None,
            poses: Default::default(),
            input: Default::default(),
            projection: Default::default(),
            lifecycle: frame::scope::LifecycleRuntime::take(app.world_mut()),
            captures: render::native_adapter::NativeCaptureDelivery::take(app.world_mut()),
            manifest: crate::run_manifest::ManifestRuntime::take(app.world_mut()),
            resolution: render::ResolutionRuntime::take(app.world_mut()),
            products: render::RenderProductRuntime::take(app.world()),
            render_diag: render::diag::render_frame_diag::RenderDiagRuntime::take(app.world_mut()),
            screenshots: render::diag::capture::CaptureRuntime::take(app.world()),
            retirement: Default::default(),
            load_tasks: Default::default(),
            spans: crate::native_frame_spans::NativeFrameSpans::new(
                app.is_plugin_added::<render::RenderPlugin>(),
            ),
            messages: crate::native_messages::NativeMessageRuntime::take(app.world_mut()),
            console_tail: console::ConsoleTailRuntime::new(
                app.is_plugin_added::<console::ConsolePlugin>(),
            ),
            loading_ui: Default::default(),
            window_controls: Default::default(),
            audio_worker: app.world_mut().remove_resource::<audio::AudioWorker>(),
            audio_submission: Default::default(),
            probe_census: Default::default(),
            preview_capture: Default::default(),
            overlay_screen: Default::default(),
            menu_strings: Default::default(),
            frontend_audio: Default::default(),
            exit: app.world().resource::<frame::ExitRequests>().clone(),
            gpu: app
                .world_mut()
                .remove_resource::<crate::plugins::NativeGpuOwner>(),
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
            frame::pose_bridge::publish_world_poses(main, &mut self.poses);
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
        let _ = main.try_run_schedule(PreUpdate);
        self.menu_strings.update(main);
        self.frontend_audio.update(main);
        self.load_tasks.start(main);
        let lifecycle = self.lifecycle.commit(main);
        if lifecycle.loading_scope {
            self.load_tasks.cancel(main);
        }
        boundaries.merge(lifecycle);
        self.spans.end_preupdate();
        frame::clock_bridge::run_fixed_steps(main, clocks);
        net::authority::runtime::end_fixed_span(main);
        if crate::native_exit::requested() {
            self.exit.request(130);
        }
        let _ = main.try_run_schedule(Update);
        self.window_controls.apply(main);
        self.loading_ui.update(main);
        self.console_tail.save_settings(main);
        self.render_diag.update(main);
        self.screenshots.update(main);
        self.retirement.update(main);
        self.resolution.update(main);
        self.spans.begin_postupdate();
        frame::pose_bridge::publish_world_poses(main, &mut self.poses);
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
