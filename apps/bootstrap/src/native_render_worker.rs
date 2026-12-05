//! Native frame ownership. The window loop takes the startup registration
//! storage and owns frame transfer, execution and shutdown explicitly.
use bevy_app::{SpawnScene, prelude::*};
use bevy_ecs::prelude::*;
use frame::render_runtime::{NativeRenderRegistration, RenderRuntime};
use gpu_core::worker::FrameWorker;

struct RenderWorker {
    transport: FrameWorker<RenderRuntime>,
}
impl RenderWorker {
    fn receive(&self) -> Option<RenderRuntime> {
        futures_lite::future::block_on(self.transport.receive())
    }
    fn update(&self, main: &mut World) {
        let next = {
            let _receive = perf::span!("receive_render_world", "iw4l.render");
            self.receive()
        };
        if let Some(mut render) = next {
            render.transfer(main);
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
}
impl NativeFrameLoop {
    pub fn take(app: &mut App) -> Self {
        let pipelined = app.is_plugin_added::<NativeRenderWorkerPlugin>();
        let render = NativeRenderRegistration::take(app).map(|render| {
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
        }
    }

    pub fn update(&mut self, app: &mut App) {
        let main = app.world_mut();
        if !self.started {
            let _ = main.try_run_schedule(frame::scope::LifecycleBoundary);
            let _ = main.try_run_schedule(PreStartup);
            let _ = main.try_run_schedule(Startup);
            frame::pose_bridge::publish_world_poses(main, &mut self.poses);
            let _ = main.try_run_schedule(PostStartup);
            self.clocks = Some(frame::clock_bridge::take_clock_runtime(main));
            self.started = true;
        }
        let clocks = self.clocks.as_mut().expect("native clock owner");
        frame::clock_bridge::update_frame_clocks(main, clocks);
        let _ = main.try_run_schedule(First);
        let _ = main.try_run_schedule(PreUpdate);
        let _ = main.try_run_schedule(frame::scope::LifecycleBoundary);
        let _ = main.try_run_schedule(frame::clock_bridge::BeforeFixedSteps);
        frame::clock_bridge::run_fixed_steps(main, clocks);
        let _ = main.try_run_schedule(frame::clock_bridge::AfterFixedSteps);
        let _ = main.try_run_schedule(Update);
        let _ = main.try_run_schedule(SpawnScene);
        let _ = main.try_run_schedule(frame::pose_bridge::BeforeWorldPoses);
        frame::pose_bridge::publish_world_poses(main, &mut self.poses);
        let _ = main.try_run_schedule(PostUpdate);
        let _ = main.try_run_schedule(Last);
        match &mut self.render {
            Some(RenderOwner::Inline(render)) => {
                render.transfer(main);
                render.execute();
            }
            Some(RenderOwner::Worker(worker)) => worker.update(main),
            None => {}
        }
        // As before, extraction observes the application frame before its
        // change trackers are advanced.
        main.clear_trackers();
    }

    /// The surface owner must be released before the native display.
    pub fn shutdown(&mut self, app: &App) {
        drop(self.render.take());
        if let Some(gpu) = app.world().get_resource::<crate::plugins::NativeGpuOwner>() {
            let _ = gpu.0.device.poll(gpu_core::wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(15)),
            });
        }
    }
}
