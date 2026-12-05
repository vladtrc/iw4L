//! Temporary ECS storage bridge for the native frame owner. Registration is
//! detached from the application schedule before the native host starts.
use bevy_ecs::prelude::*;
pub use runtime_contracts::scope::ScopeBoundaries;
pub use render_contracts::native_camera::{FrameCamera, NativeViewId};
/// The renderer owns its native state directly. Only migration adapters
/// receive the legacy worlds during transfer and recording.
pub trait NativeFrameExecution: Send + Sync + 'static {
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
    fn initialize(&mut self, gpu: render_contracts::device::NativeGpuHandles);
    fn transfer(
        &mut self,
        main: &mut World,
        driver: NativeFrameDriver,
        boundaries: ScopeBoundaries,
        layers: &mut NativeFrameLayers,
    );
    fn execute(&mut self, layers: &mut NativeFrameLayers);
}

#[derive(Default)]
pub struct RenderRuntime {
    execution: Option<Box<dyn NativeFrameExecution>>,
    gpu: Option<render_contracts::device::NativeGpuHandles>,
    initialized: bool,
    driver: NativeFrameDriver,
    layers: NativeFrameLayers,
}

#[derive(Resource, Default)]
pub struct NativeRenderRegistration(RenderRuntime);
impl NativeRenderRegistration {
    pub fn exists(world: &World) -> bool {
        world.contains_resource::<Self>()
    }
    pub fn get(world: &mut World) -> Option<&mut Self> {
        world.get_resource_mut::<Self>().map(Mut::into_inner)
    }
    pub fn take(world: &mut World) -> Option<RenderRuntime> {
        world
            .remove_resource::<Self>()
            .map(|registration| registration.0)
    }
    pub fn set_execution(&mut self, execution: impl NativeFrameExecution) {
        self.0.execution = Some(Box::new(execution));
    }
    pub fn execution_mut<T: NativeFrameExecution>(&mut self) -> Option<&mut T> {
        self.0.execution.as_mut()?.as_any_mut().downcast_mut()
    }
    pub fn set_gpu(&mut self, gpu: render_contracts::device::NativeGpuHandles) {
        self.0.gpu = Some(gpu);
    }
    pub fn driver_mut(&mut self) -> &mut NativeFrameDriver {
        &mut self.0.driver
    }
    pub fn set_ui_layer<L: NativeLayerTransfer>(&mut self, layer: L) {
        self.0.layers.ui = Some(Box::new(layer));
        self.0.driver.transfer_ui = Some(transfer_layer::<L>);
    }
    pub fn set_scaled_background<L: NativeLayerTransfer>(&mut self, layer: L) {
        self.0.layers.scaled_background = Some(Box::new(layer));
        self.0.driver.transfer_scaled = Some(transfer_layer::<L>);
    }
    pub fn set_static_layers(&mut self, layers: NativeFrameLayers) {
        self.0.layers = layers;
        self.0.driver.transfer_ui = None;
        self.0.driver.transfer_scaled = None;
    }
}

pub fn native_view_id(source: Entity) -> NativeViewId {
    NativeViewId(source.to_bits())
}

#[derive(Default, Clone, Copy)]
pub struct NativeFrameDriver {
    pub transfer_world: Option<fn(&mut World, &render_contracts::device::NativeDevice) -> bool>,
    transfer_ui: Option<fn(&mut World, &mut dyn NativeFrameLayer)>,
    transfer_scaled: Option<fn(&mut World, &mut dyn NativeFrameLayer)>,
}

pub trait NativeLayerTransfer: NativeFrameLayer {
    fn transfer(&mut self, main: &mut World);
}

fn transfer_layer<L: NativeLayerTransfer>(main: &mut World, layer: &mut dyn NativeFrameLayer) {
    (layer as &mut dyn std::any::Any)
        .downcast_mut::<L>()
        .expect("registered layer type")
        .transfer(main);
}

impl NativeFrameDriver {
    pub fn transfer_layers(&self, main: &mut World, layers: &mut NativeFrameLayers) {
        if let (Some(transfer), Some(layer)) = (self.transfer_ui, layers.ui.as_deref_mut()) {
            transfer(main, layer);
        }
        if let (Some(transfer), Some(layer)) = (self.transfer_scaled, layers.scaled_background.as_deref_mut()) {
            transfer(main, layer);
        }
    }
}

impl RenderRuntime {
    pub fn transfer(&mut self, main: &mut World, boundaries: ScopeBoundaries) {
        if let Some(execution) = &mut self.execution {
            if !self.initialized {
                execution.initialize(self.gpu.take().expect("native GPU registration"));
                self.initialized = true;
            }
            execution.transfer(main, self.driver, boundaries, &mut self.layers);
        }
    }
    pub fn execute(&mut self) {
        if let Some(execution) = &mut self.execution {
            execution.execute(&mut self.layers);
        }
    }
}

pub fn register_native_render_world(world: &mut World) {
    world.init_resource::<NativeRenderRegistration>();
}

pub use render_contracts::layers::{NativeFrameLayer, NativeFrameLayers, NativeLayerFrame};
