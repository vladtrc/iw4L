use crate::drawsurf::{self, InstalledRenderWorld, PublishedRenderFrame};
use crate::contracts::{
    commands::NativeRenderContext,
    device::NativeGpuHandles,
    native_camera::{FrameCamera, NativeFrameViews, NativeViewId},
};

#[derive(Default)]
pub struct NativeRenderShared {
    pub installed_world: InstalledRenderWorld,
    pub frame: PublishedRenderFrame,
    pub image_handles: drawsurf::ExtractedRuntimeImageHandles,
    pub postfx: drawsurf::ExtractedPostFx,
    pub working_set: drawsurf::ColourWorkingSet,
    pub warmup: crate::WorldPipelineWarmup,
    pub skin_failure: crate::contracts::SkinFailure,
    pub present_ack: crate::contracts::WorldPresentAck,
    pub(crate) skin_support: crate::SkinSupport,
    pub(crate) uploaded: drawsurf::RuntimeUploadedImageRegistry,
    pub(in crate::drawsurf) floatz: Option<drawsurf::floatz::ExactFloatZResolve>,
    pub(in crate::drawsurf) texture_table: drawsurf::texture_table::ExactTextureTable,
    pub(crate) world_ready: bool,
}

impl NativeRenderShared {
    pub(crate) fn reset_live_scope(&mut self) {
        self.warmup = Default::default();
        self.working_set = Default::default();
        self.skin_failure = Default::default();
        self.present_ack = Default::default();
        self.installed_world = Default::default();
        self.frame = Default::default();
        self.image_handles = Default::default();
        self.uploaded = Default::default();
        self.postfx = Default::default();
        self.texture_table = Default::default();
        if let Some(floatz) = self.floatz.as_mut() {
            floatz.reset_live_scope();
        }
        self.world_ready = false;
    }
}

pub trait NativeScenePass: Send + Sync + 'static {
    fn initialize(&mut self, _gpu: &NativeGpuHandles) {}
    fn transfer_hud(&mut self, _frame: &crate::contracts::hud_frame::HudTessGpuFrame) {}
    fn reset(&mut self) {}
    fn prepare_assets(&mut self, _shared: &mut NativeRenderShared) {}
    fn upload(
        &mut self,
        _shared: &mut NativeRenderShared,
        _gpu: &NativeGpuHandles,
        _commands: &mut crate::resources::commands::CommandBatch,
    ) {
    }
    fn retire(&mut self, _queue: &crate::contracts::NativeQueue) {}
    fn prepare(
        &mut self,
        _shared: &mut NativeRenderShared,
        _views: &NativeFrameViews,
        _gpu: &NativeGpuHandles,
    ) {
    }
    fn record(
        &mut self,
        shared: &mut NativeRenderShared,
        id: NativeViewId,
        view: &FrameCamera,
        context: &mut NativeRenderContext,
        gpu: &NativeGpuHandles,
    );
}

#[derive(Default)]
pub struct NativeScenePasses {
    pub scene: Option<Box<dyn NativeScenePass>>,
    pub sun: Option<Box<dyn NativeScenePass>>,
    pub effects: Option<Box<dyn NativeScenePass>>,
    pub hud: Option<Box<dyn NativeScenePass>>,
}
impl NativeScenePasses {
    pub(crate) fn initialize(&mut self, gpu: &NativeGpuHandles) {
        for pass in [
            &mut self.scene,
            &mut self.sun,
            &mut self.effects,
            &mut self.hud,
        ]
        .into_iter()
        .flatten()
        {
            pass.initialize(gpu);
        }
    }
}
