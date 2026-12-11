use crate::contracts::{ShadowWorldSpan, triangles_list_run_continues};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmodelRigidFlush {
    pub entry_start: u32,
    pub entry_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrianglesListFlush {
    pub vertex_count: u32,
    pub base_index: u32,
    pub tri_count: u32,

    pub rebind_streams: bool,
    pub first_vertex: u32,

    pub entry_start: u32,
    pub entry_count: u32,
}

pub fn tess_triangles_list_generic(
    entries: &[ShadowWorldSpan],
    mut sort_key_run_ends: impl FnMut(u32, u32) -> bool,
) -> Vec<TrianglesListFlush> {
    let mut flushes = Vec::new();
    let mut iter = entries.iter();
    let Some(first) = iter.next() else {
        return flushes;
    };

    let mut base_index = first.base_index;
    let mut tri_count = first.tri_count;
    let mut first_vertex = first.first_vertex;
    let mut vertex_count = first.vertex_count;
    let mut sort_key = first.sort_key;
    let mut prev_first_vertex: Option<u32> = None;
    let mut entry_start = 0u32;
    let mut entry_count = 1u32;

    for (entry_i, next) in iter.enumerate() {
        let continues = triangles_list_run_continues(base_index, tri_count, first_vertex, next)
            && !(next.sort_key != sort_key && sort_key_run_ends(sort_key, next.sort_key));
        if continues {
            tri_count += next.tri_count;
            vertex_count = vertex_count.max(next.vertex_count);
            sort_key = next.sort_key;
            entry_count += 1;
            continue;
        }
        flushes.push(TrianglesListFlush {
            vertex_count,
            base_index,
            tri_count,
            rebind_streams: prev_first_vertex != Some(first_vertex),
            first_vertex,
            entry_start,
            entry_count,
        });
        prev_first_vertex = Some(first_vertex);
        base_index = next.base_index;
        tri_count = next.tri_count;
        first_vertex = next.first_vertex;
        vertex_count = next.vertex_count;
        sort_key = next.sort_key;

        entry_start = entry_i as u32 + 1;
        entry_count = 1;
    }

    flushes.push(TrianglesListFlush {
        vertex_count,
        base_index,
        tri_count,
        rebind_streams: prev_first_vertex != Some(first_vertex),
        first_vertex,
        entry_start,
        entry_count,
    });
    flushes
}
