//! Temporary ECS storage bridge for the native frame owner. Registration is
//! detached from the application schedule before the native host starts.
use bevy_app::App;
use bevy_ecs::prelude::*;
use std::collections::{HashMap, HashSet};
/// The renderer owns its native state directly. Only migration adapters
/// receive the legacy worlds during transfer and recording.
pub trait NativeFrameExecution: Send + Sync + 'static {
    fn initialize(&mut self, render: &mut World);
    fn transfer(&mut self, main: &mut World, render: &mut World);
    fn execute(
        &mut self,
        render: &mut World,
        driver: NativeFrameDriver,
        passes: &mut NativeViewPasses,
    );
}

#[derive(Default)]
pub struct RenderRuntime {
    execution: Option<Box<dyn NativeFrameExecution>>,
    world: World,
    entities: HashMap<Entity, Entity>,
    initialized: bool,
    driver: NativeFrameDriver,
    passes: NativeViewPasses,
}

/// Startup-only owner for legacy render storage. It is not an application or
/// a schedule and is removed from the main world before the first frame.
#[derive(Resource, Default)]
pub struct NativeRenderRegistration(RenderRuntime);

impl NativeRenderRegistration {
    pub fn exists(app: &App) -> bool {
        app.world().contains_resource::<Self>()
    }
    pub fn get(app: &mut App) -> Option<&mut Self> {
        app.world_mut()
            .get_resource_mut::<Self>()
            .map(Mut::into_inner)
    }
    pub fn take(app: &mut App) -> Option<RenderRuntime> {
        app.world_mut()
            .remove_resource::<Self>()
            .map(|registration| registration.0)
    }
    pub fn set_execution(&mut self, execution: impl NativeFrameExecution) {
        self.0.execution = Some(Box::new(execution));
    }
    pub fn driver_mut(&mut self) -> &mut NativeFrameDriver {
        &mut self.0.driver
    }
    pub fn passes_mut(&mut self) -> &mut NativeViewPasses {
        &mut self.0.passes
    }
    pub fn set_passes(&mut self, passes: NativeViewPasses) -> &mut Self {
        self.0.passes = passes;
        self
    }
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.0.world
    }
    pub fn init_resource<R: Resource + FromWorld>(&mut self) -> &mut Self {
        self.0.world.init_resource::<R>();
        self
    }
    pub fn insert_resource<R: Resource>(&mut self, resource: R) -> &mut Self {
        self.0.world.insert_resource(resource);
        self
    }
}

#[derive(Component, Clone, Copy)]
pub struct NativeRenderEntity(Entity);
impl NativeRenderEntity {
    pub fn id(&self) -> Entity {
        self.0
    }
}
#[derive(Component, Default)]
pub struct SyncNativeRender;

#[derive(Default, Clone, Copy)]
pub struct NativeFrameDriver {
    pub after_present: Option<fn(&mut World)>,
    pub transfer_world: Option<fn(&mut World, &mut World)>,
    pub transfer_products: Option<fn(&mut World, &mut World)>,
    pub begin_transfer: Option<fn(&World)>,
    pub finish_transfer: Option<fn(&World, f32)>,
}

fn sync_entities(main: &mut World, render: &mut World, entities: &mut HashMap<Entity, Entity>) {
    let active: HashSet<_> = main
        .query_filtered::<Entity, With<SyncNativeRender>>()
        .iter(main)
        .collect();
    entities.retain(|source, target| {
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
}

impl RenderRuntime {
    pub fn transfer(&mut self, main: &mut World) {
        let render = &mut self.world;
        let driver = self.driver;
        if let Some(begin) = driver.begin_transfer {
            begin(render);
        }
        let started = std::time::Instant::now();
        if !self.initialized {
            if let Some(execution) = &mut self.execution {
                execution.initialize(render);
            }
            self.initialized = true;
        }
        sync_entities(main, render, &mut self.entities);
        if let Some(execution) = &mut self.execution {
            execution.transfer(main, render);
        }
        for transfer in [driver.transfer_world, driver.transfer_products]
            .into_iter()
            .flatten()
        {
            transfer(main, render);
        }
        if let Some(ui) = self.passes.ui.as_mut() {
            ui.transfer(main);
        }
        if let Some(scaled) = self.passes.scaled_background.as_mut() {
            scaled.transfer(main);
        }
        if let Some(finish) = driver.finish_transfer {
            finish(render, started.elapsed().as_secs_f32() * 1000.0);
        }
    }

    pub fn execute(&mut self) {
        if let Some(execution) = &mut self.execution {
            execution.execute(&mut self.world, self.driver, &mut self.passes);
        }
        self.world.clear_trackers();
    }
}

pub fn register_native_render_world(app: &mut App) {
    app.init_resource::<NativeRenderRegistration>();
}

/// A native layer owns its transfer snapshot and its renderer directly.
pub trait NativeFrameLayer: Send + Sync + 'static {
    fn transfer(&mut self, _main: &mut World) {}
    fn record(&mut self, frame: NativeLayerFrame<'_>) -> Option<gpu_core::wgpu::CommandEncoder>;
}

/// The layer receives the actual owned view target, never a render world.
pub struct NativeLayerFrame<'a> {
    pub id: Entity,
    pub target: &'a render_contracts::FrameViewTarget,
    pub device: &'a render_contracts::device::NativeDevice,
    pub queue: &'a render_contracts::device::NativeQueue,
}

#[derive(Default)]
pub struct NativeViewPasses {
    pub scene: Option<fn(&mut World, Entity)>,
    pub geometry_diagnostic: Option<fn(&mut World, Entity)>,
    pub sun: Option<fn(&mut World, Entity)>,
    pub effects: Option<fn(&mut World, Entity)>,
    pub hud: Option<fn(&mut World, Entity)>,
    pub ui: Option<Box<dyn NativeFrameLayer>>,
    pub scaled_background: Option<Box<dyn NativeFrameLayer>>,
}
