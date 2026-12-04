//! Temporary ECS bridge for the native frame owner. This sub-app has no
//! renderer plugin, graphics resources or camera implementation of its own.
use bevy_app::{App, AppLabel, SubApp};
use bevy_ecs::prelude::*;
use std::collections::{HashMap, HashSet};
#[derive(Resource, Default)]
struct RenderEntities(HashMap<Entity, Entity>);

#[derive(AppLabel, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct NativeRenderApp;

#[derive(Component, Clone, Copy)]
pub struct NativeRenderEntity(Entity);
impl NativeRenderEntity {
    pub fn id(&self) -> Entity {
        self.0
    }
}
#[derive(Component, Default)]
pub struct SyncNativeRender;

#[derive(Resource, Default, Clone, Copy)]
pub struct NativeFrameDriver {
    pub initialize: Option<fn(&mut World)>,
    pub execute: Option<fn(&mut World)>,
    pub after_present: Option<fn(&mut World)>,
    pub worker_thread: bool,
    pub transfer_core: Option<fn(&mut World, &mut World)>,
    pub transfer_world: Option<fn(&mut World, &mut World)>,
    pub transfer_products: Option<fn(&mut World, &mut World)>,
    pub transfer_ui: Option<fn(&mut World, &mut World)>,
    pub transfer_scaled_target: Option<fn(&mut World, &mut World)>,
    pub begin_transfer: Option<fn(&World)>,
    pub finish_transfer: Option<fn(&World, f32)>,
}

pub fn execute_native_frame(world: &mut World) {
    if let Some(execute) = world.resource::<NativeFrameDriver>().execute {
        execute(world);
    }
}

#[derive(Resource)]
struct Initialized;

fn initialize_frame_world(_: &mut World, render: &mut World) {
    if !render.contains_resource::<Initialized>() {
        if let Some(initialize) = render.resource::<NativeFrameDriver>().initialize {
            initialize(render);
        }
        render.insert_resource(Initialized);
    }
}

fn sync_entities(main: &mut World, render: &mut World) {
    let active: HashSet<_> = main
        .query_filtered::<Entity, With<SyncNativeRender>>()
        .iter(main)
        .collect();
    let mut entities = render
        .remove_resource::<RenderEntities>()
        .unwrap_or_default();
    entities.0.retain(|source, target| {
        if active.contains(source) {
            return true;
        }
        render.despawn(*target);
        if let Ok(mut source) = main.get_entity_mut(*source) {
            source.remove::<NativeRenderEntity>();
        }
        false
    });
    for source in active {
        let target = *entities
            .0
            .entry(source)
            .or_insert_with(|| render.spawn_empty().id());
        if main
            .get::<NativeRenderEntity>(source)
            .map(NativeRenderEntity::id)
            != Some(target)
        {
            main.entity_mut(source).insert(NativeRenderEntity(target));
        }
    }
    render.insert_resource(entities);
}

fn transfer_frame(main: &mut World, render: &mut World) {
    let driver = *render.resource::<NativeFrameDriver>();
    if let Some(begin) = driver.begin_transfer {
        begin(render);
    }
    let started = std::time::Instant::now();
    initialize_frame_world(main, render);
    sync_entities(main, render);
    if let Some(transfer) = driver.transfer_core {
        transfer(main, render);
    }
    if let Some(transfer) = driver.transfer_world {
        transfer(main, render);
    }
    if let Some(transfer) = driver.transfer_products {
        transfer(main, render);
    }
    if let Some(transfer) = driver.transfer_ui {
        transfer(main, render);
    }
    if let Some(transfer) = driver.transfer_scaled_target {
        transfer(main, render);
    }
    if let Some(finish) = driver.finish_transfer {
        finish(render, started.elapsed().as_secs_f32() * 1000.0);
    }
    if !driver.worker_thread {
        execute_native_frame(render);
    }
}

pub fn register_native_render_world(app: &mut App) {
    let mut render = SubApp::new();
    render
        .init_resource::<crate::NativeViewPasses>()
        .init_resource::<NativeFrameDriver>();
    render.set_extract(transfer_frame);
    app.insert_sub_app(NativeRenderApp, render);
}
