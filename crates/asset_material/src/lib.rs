mod reference_codes;
pub use reference_codes::*;
mod reference_techniques;
pub use reference_techniques::*;
pub mod material_bindings;
pub use material_bindings::{
    MaterialFogInputs, MaterialFogSunInputs, MaterialFogVolumeInputs, MaterialFrameBindingInputs,
    MaterialLayerBindingInputs, MaterialLightOverrides, MaterialLocalLightInputs,
    MaterialSunInputs, MaterialWorldBindingInputs, PreparedMaterialBindings, StaleMaterialBindings,
    compile_material_bindings, fog_color_linear_and_gamma,
};
pub mod material_compile;
pub use material_compile::compile_material_catalog;
pub mod material_catalog;
pub mod material_draw;
pub mod material_images;
mod ui_material_images;
pub use ui_material_images::{UiImageBuild, UiImagePublication};
pub mod vertex_layout {
    pub use render_material::{IW4_VERTEX_LAYOUT, VertexLayout, WORLD_LAYER_HOST_STRIDE};
}
pub use vertex_layout::*;

pub use asset_core::*;
pub use asset_transport::{
    LoadProgress, StageHandle, cache_flight, cache_get, cache_put, fnv1a64, fnv1a64_more,
};
pub use material_catalog::*;
pub use material_draw::*;
pub use material_images::*;

pub mod asset_graph {
    pub use asset_core::*;
}
pub mod progress {
    pub use asset_transport::progress::*;
}

pub use material_compile::compile_material_state;

mod texture_data;
pub use texture_data::{SharedTexels, TextureData, linear_sampler};

mod native_capture;
pub use native_capture::*;

mod gpu_materials;
pub use gpu_materials::{GpuMaterial,GpuMaterialConstant,GpuMaterialTable,GpuTextureRef};
