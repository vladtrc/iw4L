#![no_std]
#![forbid(unsafe_code)]

mod alloc;
mod allow;
mod bounds;
mod box_surfaces;
mod clip;
mod copy;
mod generate;
mod limits;
mod mesh;
mod pool;
mod xsurface;

pub use alloc::{
    FX_MARK_STAGING_POINT_STRIDE, FX_MARK_STAGING_TRI_STRIDE,
    FX_MARKS_INIT_ALLOCED_COUNT, FxAllocMarkRequest, FxMarkConstructed,
    alloc_and_construct_mark, mark_point_groups_for_count, mark_world_brushes_invokes_callback,
};
pub use allow::{
    FxMarkAllow, GFX_SURFACE_MATERIAL_OFF, MarkWorldAllowCensus, R_ALLOW_MARKS_GAME_FLAGS_MASK,
    mark_allow, mark_include_in_world_clip,
    mark_material_allows_marks,
};
pub use bounds::{
    MarkWorldBoundsHits, mark_model_local_box, mark_sorted_bit_surf, mark_sphere_hits_bounds, };
pub use box_surfaces::{
    MarkBoxSurfaces, MarkBoxSurfacesCensus, MarkCellAabbTree, mark_box_surfaces,
    mark_box_surfaces_words,
};
pub use clip::{
    FxMarkEmitRefuse, FxMarkStagingPoint, FxMarkStagingTri, FxWorldMarkPoint, MarkProjection,
    MarkReceiverAttributes, MarkReceiverGeometry, MarkStagingBuffer, MarkTriangleAttributes,
    MarkWorldClipCensus, MarkWorldStaging, mark_chop_world_poly_behind_plane,
    mark_chop_world_triangle_points, mark_context_from_smodel, mark_context_from_world_surface, mark_context_lmap,
    mark_context_primary_light, mark_context_probe, mark_fragment_clip_planes,
    mark_is_triangle_rejected, mark_setup_world_clip_points,
};
pub use copy::{
    FX_MARK_CONTEXT_SIZE, FX_POINT_GROUP_CHAIN_NONE, FX_TRI_GROUP_CHAIN_NONE, FxPointGroup,
    FxTriGroup, copy_mark_points, copy_mark_tris, mark_contexts_equal, mark_tri_groups_for_staging, mark_tri_pack_count,
};
pub use generate::{
    FxGenerateMarkVertsPacked, MarkFragmentsAgainst, MarkGenerateAddEntity, MarkGoDispatch,
    MarkReceiver, MarkWorldMesh, impact_mark_material, impact_mark_models_generate, impact_mark_outer_gate,
    impact_mark_skip_world_from_stored_bolt, };
pub use limits::{
    GFX_MARK_SURF_INDEX_LIMIT, GFX_MARK_SURF_LIMIT,
    GFX_MARK_SURF_VERT_LIMIT, GFX_SURFACE_LIGHTMAP_NONE, GFX_WORLD_VERTEX_STRIDE,
    R_MARK_CHOP_BEHIND, R_MARK_CHOP_MAX_POINTS, R_MARK_CHOP_ON_PLANE, R_MARK_CLIP_PLANE_COUNT,
    R_MARK_FRAGMENTS_MAX_POINTS, R_MARK_FRAGMENTS_MAX_TRIS,
    R_MARK_FRAGMENTS_WORLD_SURF_STACK, R_MARK_TRI_REJECT_LEN_SQ_SCALE,
};
pub use mesh::{
    GFX_MARK_MESH_BINORMAL_SIGN, GFX_MARK_MESH_VERTEX_STRIDE, GfxMarkMeshBudget, add_mark_mesh_draw_surf,
    generate_mark_verts_begin, mark_context_is_world_list, mark_mesh_index_reserve,
    pack_mark_model_vertex, pack_mark_world_vertex, reserve_mark_mesh_indices,
    reserve_mark_mesh_verts,
};
pub use pool::{
    FX_MARK_HANDLE_NONE, FX_MARK_STRIDE, FX_MARKS_ACTIVE_LIMIT,
    FX_MARKS_LIMIT, FX_POINT_GROUP_LIMIT, FX_POINT_GROUP_NEXT_NONE,
    FX_POINT_GROUP_STRIDE, FX_TRI_GROUP_LIMIT, FX_TRI_GROUP_NEXT_NONE, FX_TRI_GROUP_STRIDE,
    init_mark_next_handle, init_point_next_slot, init_tri_next_slot, mark_handle_for_slot,
    mark_handle_from_byte_offset,
};
pub use xsurface::{
    XSurfaceCollisionLeaf, XSurfaceCollisionNode, XSurfaceCollisionTree, XSurfaceVisitError,
    xsurface_visit_triangles_in_aabb,
};
