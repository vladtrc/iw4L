//! Temporary ECS bridge for the native frame owner. This sub-app has no
//! renderer plugin, graphics resources or camera implementation of its own.
use bevy_app::{App, AppLabel};
use bevy_ecs::{
    prelude::*,
    schedule::{Schedule, ScheduleLabel, SystemSet},
};
use bevy_extract::ExtractPlugin;
pub use bevy_extract::{Extract, ExtractSchedule, MainWorld};

#[derive(AppLabel, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NativeRenderApp;

pub type NativeRenderEntity = bevy_extract::SubEntity<NativeRenderApp>;
pub type SyncNativeRender = bevy_extract::SyncToSubWorld<NativeRenderApp>;

#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeRender;

#[derive(ScheduleLabel, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeRenderStartup;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NativeRenderStage {
    ExtractCommands,
    PrepareAssets,
    PrepareMeshes,
    CreateViews,
    Specialize,
    PrepareViews,
    Queue,
    PhaseSort,
    Prepare,
    PrepareResources,
    PrepareBindGroups,
    Render,
    Cleanup,
    PostCleanup,
}

fn frame_schedule() -> Schedule {
    use NativeRenderStage::*;
    let mut schedule = Schedule::new(NativeRender);
    schedule.configure_sets(
        (
            ExtractCommands,
            PrepareAssets,
            PrepareMeshes,
            CreateViews,
            Specialize,
            PrepareViews,
            Queue,
            PhaseSort,
            Prepare,
            Render,
            Cleanup,
            PostCleanup,
        )
            .chain_weak(),
    );
    schedule.configure_sets(
        (PrepareResources, PrepareBindGroups)
            .chain_weak()
            .in_set(Prepare),
    );
    schedule
}

#[derive(Resource)]
struct Initialized;

fn initialize_frame_world(_: &mut World, render: &mut World) {
    if !render.contains_resource::<Initialized>() {
        render.run_schedule(NativeRenderStartup);
        render.insert_resource(Initialized);
    }
}

pub fn register_native_render_world(app: &mut App) {
    app.add_plugins(ExtractPlugin::<NativeRenderApp>::new(
        initialize_frame_world,
        frame_schedule,
        NativeRender.intern(),
        NativeRenderStage::ExtractCommands.intern(),
        NativeRenderStage::PostCleanup.intern(),
    ));
    let render = app
        .get_sub_app_mut(NativeRenderApp)
        .expect("native frame world");
    render.update_schedule = Some(NativeRender.intern());
    render.init_schedule(NativeRenderStartup);
    render.edit_schedule(NativeRenderStartup, |schedule| {
        schedule.set_executor(bevy_ecs::schedule::SingleThreadedExecutor::new());
    });
}
