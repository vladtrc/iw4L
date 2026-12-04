//! Explicitly owned render worker. The temporary SubApp adapter is transferred
//! through a one-frame bounded channel; the thread is joined before the native
//! display is destroyed.
use bevy_app::prelude::*;
use bevy_app::{AppLabel, SubApp};
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::MainThreadExecutor;
use bevy_tasks::ComputeTaskPool;
use frame::render_runtime::NativeRenderApp;
use gpu_core::worker::FrameWorker;

#[derive(AppLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct NativeRenderExtract;

#[derive(Resource)]
struct RenderWorker {
    transport: FrameWorker<SubApp>,
    executor: MainThreadExecutor,
}

impl RenderWorker {
    fn receive(&self) -> Option<SubApp> {
        ComputeTaskPool::get()
            .scope_with_executor(true, Some(&*self.executor.0), |scope| {
                scope.spawn(self.transport.receive());
            })
            .pop()
            .flatten()
    }
}

impl Drop for RenderWorker {
    fn drop(&mut self) {
        self.transport.close();
        // Receive the final render world before joining. Tasks requiring the
        // main thread must be serviced during this wait.
        drop(self.receive());
        let _ = self.transport.join();
    }
}

pub(crate) struct NativeRenderWorkerPlugin;

impl Plugin for NativeRenderWorkerPlugin {
    fn build(&self, app: &mut App) {
        if app.get_sub_app(NativeRenderApp).is_none() {
            return;
        }
        app.insert_resource(MainThreadExecutor::new());
        let mut extract = SubApp::new();
        extract.set_extract(|world, _| {
            world.resource_scope(|world, worker: Mut<RenderWorker>| {
                let next = {
                    let _receive = perf::span!("receive_render_world", "iw4l.render");
                    worker.receive()
                };
                if let Some(mut render) = next {
                    render.extract(world);
                    let _dispatch = perf::span!("dispatch_render_world", "iw4l.render");
                    if worker.transport.dispatch(render).is_err() {
                        world.write_message(AppExit::error());
                    }
                } else {
                    world.write_message(AppExit::error());
                }
            });
        });
        app.insert_sub_app(NativeRenderExtract, extract);
    }

    fn cleanup(&self, app: &mut App) {
        if app.get_sub_app(NativeRenderExtract).is_none() {
            return;
        }
        let mut render = app.remove_sub_app(NativeRenderApp).expect("render adapter");
        let executor = app.world().resource::<MainThreadExecutor>().clone();
        render.world_mut().insert_resource(executor.clone());
        render
            .world_mut()
            .resource_mut::<frame::render_runtime::NativeFrameDriver>()
            .worker_thread = true;
        let transport = FrameWorker::spawn("native GPU worker", render, |render: &mut SubApp| {
            frame::render_runtime::execute_native_frame(render.world_mut());
            render.world_mut().clear_trackers();
        })
        .expect("spawn native GPU worker");
        app.insert_resource(RenderWorker {
            transport,
            executor,
        });
    }
}

/// Dispose the render adapter while the OS window and its display are alive.
pub(crate) fn shutdown(app: &mut App) {
    app.remove_sub_app(NativeRenderExtract);
    drop(app.world_mut().remove_resource::<RenderWorker>());
    drop(app.remove_sub_app(NativeRenderApp));
    if let Some(gpu) = app.world().get_resource::<crate::plugins::NativeGpuOwner>() {
        let _ = gpu.0.device.poll(gpu_core::wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(15)),
        });
    }
}
