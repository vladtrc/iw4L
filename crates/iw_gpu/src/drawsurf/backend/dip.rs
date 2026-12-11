use crate::drawsurf::backend::TrianglesListFlush;
use crate::drawsurf::backend::tess::GfxDrawPrimArgs;

pub fn prim_args_u32_index_span(args: GfxDrawPrimArgs) -> (u32, u32) {
    (args.base_index, args.tri_count.saturating_mul(3))
}

pub fn prim_args_from_world_flush(flush: TrianglesListFlush) -> GfxDrawPrimArgs {
    GfxDrawPrimArgs {
        vertex_count: flush.vertex_count,
        tri_count: flush.tri_count,
        base_index: flush.base_index,
    }
}
