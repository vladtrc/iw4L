mod admitted;
mod backend;
mod colour_submit;
mod draw;
mod exact_pipeline;
mod floatz;
mod geometry_diagnostic;
mod gpu_prepare;
mod gpu_resources;
mod hud_blood;
mod iw_tess;
mod model_lighting_tiles;
mod native_shared;
pub use native_shared::{NativeRenderShared, NativeScenePass, NativeScenePasses};
mod postfx;
mod postfx_dof;
mod resolved_scene;
pub(crate) mod scene_depth;
mod script_grade;
mod shadowmap_spot_gpu;
mod shadowmap_sun_gpu;
mod shellshock_screen;
mod smodel_cache_gpu;
mod smodel_cached;
mod state;
mod sun_effects;
mod texture_table;

pub use crate::drawsurf::backend::overlay::{
    CODE_BASE_LIGHTING_COORDS, CODE_SHADOWMAP_POLYGON_OFFSET, CODE_TEXTURE_OUTDOOR,
    CODE_TRANSPOSE_WORLD_VIEW_PROJECTION0, code_transpose_matrix_row4, code_transpose_matrix_rows,
};
pub use admitted::AdmittedExactPort;
pub use render_frame::{
    RetainedDrawItem, RetainedDrawKind, SUN_SHADOW_CASTER_TECH, SUN_SHADOW_PARTITION_COUNT,
    SurfaceSamplerInputs,
};
pub use render_material::{PackedCodeSamplerLane, RuntimeTextureBinding, TechType};
pub use render_material::{SamplerSource, SamplerTextureDimension};
pub mod gpu_contract {
    pub use render_frame::{
        TEXTURE_TABLE_2D_CAPACITY, TEXTURE_TABLE_3D_CAPACITY, TEXTURE_TABLE_CUBE_CAPACITY,
        TEXTURE_TABLE_SAMPLER_CAPACITY, WgpuBindLayoutEntry, WgpuBindingKind, WgpuLayoutRefusal,
        WgpuPassLayout, WgpuShaderVisibility, WgpuVertexAttribute, WgpuVertexBufferLayout,
        WgpuVertexFormat, derive_wgpu_pass_layout, texture_table_bind_entries,
    };
}
pub use gpu_contract::*;
pub use gpu_prepare::{
    ConstantPackRefusal, PassConstantBuffers, overlay_packed_code_on_banks, split_bind_layout,
};

pub use colour_submit::{
    CODE_TEXTURE_FLOATZ, CODE_TEXTURE_RESOLVED_POST_SUN, CODE_TEXTURE_SHADOWMAP_SPOT,
    CODE_TEXTURE_SHADOWMAP_SUN, ExtractedStaticGeometry, FocusedOwnerSubmitReport,
    FocusedOwnerSubmitState, InstalledRenderWorld, PublishedRenderFrame, RenderFrameData,
    RenderWorldData, StaticGeometryIdentity, bind_group_layout_from_entries,
    cached_lighting_port_variant, colour_ports_static, dump_shader_program_names,
    dump_sorted_material_names, surface_bounds, surface_bounds_and_aabbs,
    vertex_layouts_from_contract,
};
pub(crate) use draw::{
    initialize_drawsurf, new_drawsurf_passes, prepare_drawsurf_assets, prepare_drawsurf_frame,
    retire_drawsurf_frame,
};
pub use geometry_diagnostic::{ExtractedDiagnosticGeometry, geometry_diagnostic_enabled};
pub use gpu_resources::*;
pub(crate) use model_lighting_tiles::ModelLightingTileUploads;
pub use postfx::{ExtractedBlood, ExtractedFilm, ExtractedPostFx};
pub use postfx_dof::{DepthOfField, DofFrame, GLOW_APPLY_MATERIAL, GLOW_SETUP_MATERIAL, GlowFrame};
pub use shadowmap_spot_gpu::*;
pub use shadowmap_sun_gpu::*;
pub use smodel_cache_gpu::*;
pub use state::{ChangeState0Host, ChangeState1Host, GfxPassState};

pub use colour_submit::exit_clip_mode;

pub use d3d9_sm3::{PASS_FRAGMENT_ENTRY, PASS_VERTEX_ENTRY, PassWgsl};
pub use render_material::alpha_test_fragment_entry;

pub type ValidatedPassWgsl = PassWgsl;

use std::sync::Arc;

use render_frame::FrameProductsSnapshot;

#[derive(Clone, Debug)]
pub struct ExtractedRenderFrameProducts(pub Arc<FrameProductsSnapshot>);

impl Default for ExtractedRenderFrameProducts {
    fn default() -> Self {
        Self(Arc::new(FrameProductsSnapshot::empty()))
    }
}
