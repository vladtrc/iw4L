//! Retained frame products and renderer-facing native GPU contracts.
pub mod code_math;
pub mod code_mesh;
pub mod entries;
pub mod exec;
pub mod geometry;
pub use asset_material::runtime::gpu_contract;
pub mod shadow_streams;
pub mod shadow_geometry;
pub mod portal;
pub mod portal_plan;
pub mod portal_stencil;
pub mod products;
pub mod retained;
pub mod skinning;
pub mod sun_effects;
pub mod sun_shadow;
pub mod texture_bind;
pub mod water_sheeting;

pub use code_mesh::{
    CODE_MESH_ARGS_CAP, CODE_MESH_INDEX_CAP, CODE_MESH_VERT_CAP, CODE_MESH_VERT_STRIDE,
    GfxMeshData, reserve_code_mesh, reserve_code_mesh_indices, reserve_code_mesh_verts,
};
pub use entries::{ShadowModelSpan, ShadowWorldSpan, triangles_list_run_continues};
pub use exec::{MaterialExecFrame, OutdoorLookup, SpotShadowReceiver, WorldCamera};
pub use geometry::{
    DYNAMIC_INDEX_BUFFER_CAPACITY, PackedVertexRefusal, SmodelVertex, SurfaceLightmapId,
    SurfaceReflectionProbeId, SurfaceSamplerInputs, WorldVertex, WorldVertexRefusal,
    xmodel_tess_info_packed_arm, xmodel_tess_info_vert_decl_type,
};
pub use gpu_contract::{
    TEXTURE_TABLE_2D_CAPACITY, TEXTURE_TABLE_3D_CAPACITY, TEXTURE_TABLE_CUBE_CAPACITY,
    TEXTURE_TABLE_SAMPLER_CAPACITY, WgpuBindLayoutEntry, WgpuBindingKind, WgpuLayoutRefusal,
    WgpuPassLayout, WgpuShaderVisibility, WgpuVertexAttribute, WgpuVertexBufferLayout,
    WgpuVertexFormat, derive_wgpu_pass_layout, texture_table_bind_entries, uber_wgpu_pass_layout,
};
pub use shadow_streams::ShadowGeometryStreams;
pub use portal::{
    PortalAtlas, PortalCamera, PortalDoor, PortalOpening, PortalPair, PortalSurfaces, PortalView,
};
pub use products::{
    FrameMaterialRefusal, FrameProduct, FrameProductKind, FrameProductStatus,
    FrameProductsSnapshot, MissingProductCause, ProductTarget, SourceRevisions,
    SpotShadowFrameSlot, publish_rows,
    ModelLodFrame, ModelLodOwner,
};
pub use retained::{
    BspCameraLane, DEPTH_RANGE_BAND, GFX_DEPTH_RANGE_FULL, GFX_DEPTH_RANGE_SCENE,
    GFX_DEPTH_RANGE_VIEWMODEL, LightAttenuationBind, RENDER_FX_DEPTH_HACK, RetainedDrawItem,
    RetainedDrawKind, XMODEL_OBJECT_ID_VIEWMODEL, d3d_depth_range, depth_range_type_for_draw,
    depth_range_type_from_hack_flags, host_viewmodel_render_fx_flags, reverse_z_viewport_depth,
};
pub use sun_effects::{SunEffectsDef, SunEffectsFrame, angular_lerp};
pub use sun_shadow::{
    SUN_SHADOW_CASTER_TECH, SUN_SHADOW_FORCED_PROFILE, SUN_SHADOW_MAX_CLIP_PLANES,
    SUN_SHADOW_PARTITION_COUNT, SunShadowAtlasProfile, SunShadowClipPlanes,
    SunShadowForcedFrame, SunShadowPartition, SunShadowReceiverConstants,
    SunShadowViewport,
};
mod portal_entity;
pub use portal_entity::{PortalEntityAperture, PortalEntityInstance};
pub use texture_bind::TextureBindIdentity;


pub mod camera_state;
pub mod native_camera;
mod native_texture_views;
mod native_view_target;
mod projection;
pub use native_texture_views::{NativeTextureView, NativeTextureViews};
pub use native_view_target::FrameViewTarget;
pub use projection::publish_projection;

pub mod native_outputs;
pub mod native_view_alloc;

pub mod presentation;

pub mod capture;

pub mod surface;
pub mod window_frame;

mod frame_state;
pub use frame_state::NativeFrameState;

pub mod commands;
pub mod device;

pub mod scene_depth;

pub mod film;
pub mod image_handles;
pub mod model_lighting_atlas;
pub mod prepare_status;
pub mod skin_support;
pub use commands::{
    NativeCommands, NativeRenderContext, NativeTimingRecorder, NativeTimingResults,
};
pub use device::{NativeAdapter, NativeDevice, NativeQueue};
pub use crate::resources::texture::TextureHandle;
pub use model_lighting_atlas::{
    ModelLightingAtlasTileWrite, ModelLightingAtlasTileWrites, WorldModelLightingAtlas,
};
pub use native_camera::{
    NativeCamera, NativeMsaa, NativeSceneCamera, NativeView, NativeViewId, ViewKind,
    prepare_camera_submission,
};
pub use prepare_status::{SkinFailure, WorldPresentAck};
pub use skin_support::SkinSupport;

pub mod hud_frame;

pub mod canvas_layer;
pub mod layers;

pub use asset_material::runtime::compiled_shader;
pub use compiled_shader::{CompiledPassWgsl, CompiledShaderVariant};

pub use asset_core::{LodMetric, LodTransform};
