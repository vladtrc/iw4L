//! Native frame ownership. The window loop takes the startup registration
//! storage and owns frame transfer, execution and shutdown explicitly.
use bevy_app::{SpawnScene, prelude::*};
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
                main.write_message(AppExit::error());
            }
        } else {
            main.write_message(AppExit::error());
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
            gpu: app
                .world_mut()
                .remove_resource::<crate::plugins::NativeGpuOwner>(),
        }
    }

    pub fn update(&mut self, app: &mut App) {
        let main = app.world_mut();
        let mut boundaries = ScopeBoundaries::default();
        if !self.started {
            boundaries.merge(self.lifecycle.commit(main));
            let _ = main.try_run_schedule(PreStartup);
            let _ = main.try_run_schedule(Startup);
            frame::pose_bridge::publish_world_poses(main, &mut self.poses);
            self.projection.publish(main);
            let _ = main.try_run_schedule(PostStartup);
            self.clocks = Some(frame::clock_bridge::take_clock_runtime(main));
            self.started = true;
        }
        let clocks = self.clocks.as_mut().expect("native clock owner");
        frame::clock_bridge::update_frame_clocks(main, clocks);
        self.captures.deliver(main);
        self.spans.begin_frame();
        self.messages.advance(main);
        let _ = main.try_run_schedule(First);
        let _ = main.try_run_schedule(frame::input::BeforeNativeInput);
        self.input.publish(main);
        self.load_tasks.poll(main);
        let _ = main.try_run_schedule(PreUpdate);
        self.load_tasks.start(main);
        let lifecycle = self.lifecycle.commit(main);
        if lifecycle.loading_scope {
            self.load_tasks.cancel(main);
        }
        boundaries.merge(lifecycle);
        self.spans.end_preupdate();
        let _ = main.try_run_schedule(frame::clock_bridge::BeforeFixedSteps);
        frame::clock_bridge::run_fixed_steps(main, clocks);
        let _ = main.try_run_schedule(frame::clock_bridge::AfterFixedSteps);
        if crate::native_exit::requested() {
            main.write_message(AppExit::from_code(130));
        }
        let _ = main.try_run_schedule(Update);
        self.render_diag.update(main);
        self.screenshots.update(main);
        self.retirement.update(main);
        self.resolution.update(main);
        let _ = main.try_run_schedule(SpawnScene);
        self.spans.begin_postupdate();
        let _ = main.try_run_schedule(frame::pose_bridge::BeforeWorldPoses);
        frame::pose_bridge::publish_world_poses(main, &mut self.poses);
        self.projection.publish(main);
        let _ = main.try_run_schedule(PostUpdate);
        self.products.update(main, boundaries);
        let _ = main.try_run_schedule(Last);
        #[cfg(not(target_arch = "wasm32"))]
        bevy_tasks::tick_global_task_pools_on_main_thread();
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
