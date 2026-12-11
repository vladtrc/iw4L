/// Native index span in a model's resident geometry stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowModelSpan {
    pub setup_key: u32,
    pub index_start: u32,
    pub index_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShadowWorldSpan {
    pub sort_key: u32,
    pub tri_count: u32,
    pub base_index: u32,
    pub first_vertex: u32,
    pub vertex_count: u32,
}

pub const fn triangles_list_run_continues(
    accum_base_index: u32,
    accum_tri_count: u32,
    accum_first_vertex: u32,
    next: &ShadowWorldSpan,
) -> bool {
    accum_base_index + accum_tri_count * 3 == next.base_index
        && accum_first_vertex == next.first_vertex
}
