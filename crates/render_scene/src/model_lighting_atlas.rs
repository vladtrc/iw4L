use crate::scene_value::SceneValue;
pub use render_contracts::model_lighting_atlas::{
    ModelLightingAtlasTileWrite, WorldModelLightingAtlas as WorldModelLightingAtlasValue,
    model_lighting_tile_texels,
};
pub type ModelLightingAtlasTileWrites = SceneValue<render_contracts::ModelLightingAtlasTileWrites>;
pub type WorldModelLightingAtlas = SceneValue<WorldModelLightingAtlasValue>;

impl WorldModelLightingAtlas {
    pub fn new(
        device: &gpu_core::wgpu::Device,
        queue: &gpu_core::wgpu::Queue,
        dims: lighting_iw4::ModelLightingAtlasDims,
    ) -> Self {
        Self::wrap(WorldModelLightingAtlasValue::new(device, queue, dims))
    }
}
