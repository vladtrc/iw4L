use crate::diag::render_frame_diag::SharedRenderStagesSlot;
use crate::drawsurf::{self, InstalledRenderWorld, PublishedRenderFrame};
use render_contracts::{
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
    pub diagnostic: drawsurf::ExtractedDiagnosticGeometry,
    pub focus_submit: drawsurf::FocusedOwnerSubmitState,
    pub working_set: drawsurf::ColourWorkingSet,
    pub warmup: crate::WorldPipelineWarmup,
    pub skin_failure: render_contracts::SkinFailure,
    pub present_ack: render_contracts::WorldPresentAck,
    pub stages: Option<SharedRenderStagesSlot>,
    pub(crate) skin_support: crate::SkinSupport,
    pub(crate) uploaded: drawsurf::RuntimeUploadedImageRegistry,
    pub(in crate::drawsurf) floatz: Option<drawsurf::floatz::ExactFloatZResolve>,
    pub(in crate::drawsurf) texture_table: drawsurf::texture_table::ExactTextureTable,
    pub(in crate::drawsurf) census: drawsurf::colour_submit::ExactColourSubmitCensus,
    pub(crate) present_mark: Option<std::time::Instant>,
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
        self.diagnostic = Default::default();
        self.texture_table = Default::default();
        self.world_ready = false;
    }
}

pub trait NativeScenePass: Send + Sync + 'static {
    fn initialize(&mut self, _gpu: &NativeGpuHandles) {}
    fn transfer_hud(&mut self, _frame: &render_contracts::hud_frame::HudTessGpuFrame) {}
    fn reset(&mut self) {}
    fn prepare_assets(&mut self, _shared: &mut NativeRenderShared) {}
    fn upload(
        &mut self,
        _shared: &mut NativeRenderShared,
        _gpu: &NativeGpuHandles,
        _commands: &mut gpu_core::commands::CommandBatch,
    ) {
    }
    fn retire(&mut self, _queue: &render_contracts::NativeQueue) {}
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
    pub geometry_diagnostic: Option<Box<dyn NativeScenePass>>,
    pub sun: Option<Box<dyn NativeScenePass>>,
    pub effects: Option<Box<dyn NativeScenePass>>,
    pub hud: Option<Box<dyn NativeScenePass>>,
}
impl NativeScenePasses {
    pub(crate) fn initialize(&mut self, gpu: &NativeGpuHandles) {
        for pass in [
            &mut self.scene,
            &mut self.geometry_diagnostic,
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
