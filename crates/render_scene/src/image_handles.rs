use crate::scene_value::SceneValue;
pub use render_contracts::image_handles::{RuntimeImageHandlesData, RuntimeLightmapHandles};
pub type RuntimeImageHandles = SceneValue<render_contracts::image_handles::RuntimeImageHandles>;

impl RuntimeImageHandles {
    pub fn from_pools(
        generation_id: render_material::MaterialGenerationId,
        material_images: Vec<Option<crate::TextureHandle>>,
        material_names: Vec<String>,
        reflection_probes: Vec<Option<crate::TextureHandle>>,
        lightmaps: Vec<Option<RuntimeLightmapHandles>>,
        model_lighting: Option<crate::TextureHandle>,
    ) -> Self {
        Self::wrap(
            render_contracts::image_handles::RuntimeImageHandles::from_pools(
                generation_id,
                material_images,
                material_names,
                reflection_probes,
                lightmaps,
                model_lighting,
            ),
        )
    }
}
