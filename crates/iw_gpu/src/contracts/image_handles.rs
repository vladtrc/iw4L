use crate::contracts::TextureHandle;
use std::ops::Deref;
use std::sync::Arc;

use asset_material::runtime::MaterialGenerationId;

#[derive(Clone, Debug)]
pub struct RuntimeLightmapHandles {
    pub primary: Option<TextureHandle>,
    pub secondary: Option<TextureHandle>,
    pub secondary_b: Option<TextureHandle>,
    pub ambient_diagnostic: Option<TextureHandle>,
    pub directional_diagnostic: Option<TextureHandle>,
    pub sun_mask_diagnostic: Option<TextureHandle>,
}

#[derive(Clone, Debug, Default)]
pub struct RuntimeImageHandlesData {
    pub generation_id: MaterialGenerationId,
    pub material_images: Vec<Option<TextureHandle>>,
    pub material_names: Vec<String>,
    pub reflection_probes: Vec<Option<TextureHandle>>,
    pub lightmaps: Vec<Option<RuntimeLightmapHandles>>,
    pub model_lighting: Option<TextureHandle>,
    pub tail_only: Vec<bool>,
}

#[derive(Clone, Debug, Default)]
pub struct RuntimeImageHandles {
    inner: Arc<RuntimeImageHandlesData>,
}

impl Deref for RuntimeImageHandles {
    type Target = RuntimeImageHandlesData;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl RuntimeImageHandles {
    pub fn from_pools(
        generation_id: MaterialGenerationId,
        material_images: Vec<Option<TextureHandle>>,
        material_names: Vec<String>,
        reflection_probes: Vec<Option<TextureHandle>>,
        lightmaps: Vec<Option<RuntimeLightmapHandles>>,
        model_lighting: Option<TextureHandle>,
    ) -> Self {
        Self {
            inner: Arc::new(RuntimeImageHandlesData {
                generation_id,
                material_images,
                material_names,
                reflection_probes,
                lightmaps,
                model_lighting,
                tail_only: Vec::new(),
            }),
        }
    }

    pub fn with_tail_only(mut self, tail_only: Vec<bool>) -> Self {
        Arc::make_mut(&mut self.inner).tail_only = tail_only;
        self
    }

    pub fn make_mut(&mut self) -> &mut RuntimeImageHandlesData {
        Arc::make_mut(&mut self.inner)
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

static DEMAND_PENDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DEMAND_QUEUE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<u32>>> =
    std::sync::OnceLock::new();

pub fn request_material_image(id: u32) {
    let queue =
        DEMAND_QUEUE.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
    if let Ok(mut guard) = queue.lock() {
        if guard.insert(id) {
            DEMAND_PENDING.store(true, std::sync::atomic::Ordering::Release);
        }
    }
}

pub fn drain_requested_material_images() -> Vec<u32> {
    if !DEMAND_PENDING.load(std::sync::atomic::Ordering::Acquire) {
        return Vec::new();
    }
    let Some(queue) = DEMAND_QUEUE.get() else {
        return Vec::new();
    };
    let Ok(mut guard) = queue.lock() else {
        return Vec::new();
    };
    DEMAND_PENDING.store(false, std::sync::atomic::Ordering::Release);
    guard.drain().collect()
}
