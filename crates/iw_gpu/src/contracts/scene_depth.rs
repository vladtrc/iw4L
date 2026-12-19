use crate::contracts::{
    camera_state::NormalizedRenderTarget,
    native_camera::{NativeCamera, NativeMsaa, NativeSceneCamera},
};
use crate::resources::{
    texture::{DepthPassLoads, DepthTarget},
    wgpu::*,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

pub const SCENE_DEPTH_FORMAT: TextureFormat = TextureFormat::Depth24PlusStencil8;

#[derive(Clone)]
pub struct SceneDepthTexture {
    pub texture: Texture,
    attachment: TextureView,
    sampled: TextureView,
    loads: Arc<DepthPassLoads>,
}

impl SceneDepthTexture {
    /// A new pass-local load state over a resident depth allocation.
    pub fn from_target(
        target: &DepthTarget,
        depth_clear: Option<f32>,
        stencil_clear: Option<u32>,
    ) -> Self {
        Self {
            texture: target.texture.clone(),
            attachment: target.attachment.clone(),
            sampled: target.sampled_depth.clone(),
            loads: Arc::new(DepthPassLoads::new(depth_clear, stencil_clear)),
        }
    }

    pub fn view(&self) -> &TextureView {
        &self.sampled
    }
    pub fn get_attachment(&self, store: StoreOp) -> RenderPassDepthStencilAttachment<'_> {
        self.loads.attachment(&self.attachment, store)
    }
}

#[derive(Default)]
pub struct SceneDepthAllocations {
    device: Option<Device>,
    targets: HashMap<(Option<NormalizedRenderTarget>, u32), DepthTarget>,
}

impl SceneDepthAllocations {
    pub fn prepare<'a, Id>(
        &mut self,
        device: &Device,
        views: impl IntoIterator<
            Item = (
                Id,
                &'a NativeCamera,
                Option<&'a NativeSceneCamera>,
                &'a NativeMsaa,
            ),
        >,
    ) -> Vec<(Id, Option<SceneDepthTexture>)> {
        if self.device.as_ref() != Some(device) {
            self.targets.clear();
            self.device = Some(device.clone());
        }
        let mut live = HashSet::new();
        let mut updates = Vec::new();
        for (id, camera, settings, msaa) in views {
            let Some((settings, size)) = settings.zip(
                camera
                    .physical_target_size
                    .filter(|size| size.x > 0 && size.y > 0),
            ) else {
                updates.push((id, None));
                continue;
            };
            let key = (camera.target, msaa.samples());
            live.insert(key);
            let allocate = || {
                DepthTarget::new(
                    device,
                    "scene_depth_stencil",
                    size.x,
                    size.y,
                    msaa.samples(),
                    SCENE_DEPTH_FORMAT,
                )
            };
            let target = self.targets.entry(key).or_insert_with(allocate);
            if target.texture.width() != size.x || target.texture.height() != size.y {
                *target = allocate();
            }
            updates.push((
                id,
                Some(SceneDepthTexture::from_target(
                    target,
                    settings.depth_clear,
                    Some(0),
                )),
            ));
        }
        self.targets.retain(|key, _| live.contains(key));
        updates
    }
}
