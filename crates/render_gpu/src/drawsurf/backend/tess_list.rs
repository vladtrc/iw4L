pub use render_frame::{
    GfxSmodelRigidEntry, GfxTrianglesListEntry, GfxXModelRigidEntry,
    smodel_rigid_index_run_continues, triangles_list_run_continues,
    xmodel_rigid_index_run_continues,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmodelRigidFlush {
    pub index_byte_offset: u32,
    pub tri_count: u32,

    pub entry_start: u32,
    pub entry_count: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SmodelRigidListStep {
    pub cur: usize,

    pub more: bool,

    pub consumed: bool,
}

pub fn tess_static_model_rigid_draw_surf_list(
    entries: &[GfxSmodelRigidEntry],
    cur: usize,
    setup_ok: bool,
) -> SmodelRigidListStep {
    let end = entries.len();
    debug_assert!(cur < end);
    let key = entries[cur].packed_key;
    let mut next = cur + 1;
    while next < end && entries[next].packed_key == key {
        next += 1;
    }
    SmodelRigidListStep {
        cur: next,
        more: next != end,
        consumed: setup_ok,
    }
}

pub fn tess_static_model_rigid_draw_surf_lighting(
    run: &[GfxSmodelRigidEntry],
    tech_type_lit: bool,
) -> Vec<SmodelRigidFlush> {
    let mut flushes = Vec::new();
    if run.is_empty() {
        return flushes;
    }
    let mut accum_byte = 0;
    let mut accum_tri = 0u32;
    let mut entry_start = 0usize;
    let mut lighting = 0u16;
    for (entry_index, entry) in run.iter().enumerate() {
        if tech_type_lit && entry.lighting_handle != lighting {
            if accum_tri != 0 {
                flushes.push(SmodelRigidFlush {
                    index_byte_offset: accum_byte,
                    tri_count: accum_tri,
                    entry_start: entry_start as u32,
                    entry_count: (entry_index - entry_start) as u32,
                });
                accum_tri = 0;
                entry_start = entry_index;
            }
            lighting = entry.lighting_handle;
        }
        if !smodel_rigid_index_run_continues(accum_byte, accum_tri, entry) {
            if accum_tri != 0 {
                flushes.push(SmodelRigidFlush {
                    index_byte_offset: accum_byte,
                    tri_count: accum_tri,
                    entry_start: entry_start as u32,
                    entry_count: (entry_index - entry_start) as u32,
                });
                entry_start = entry_index;
            }
            accum_byte = entry.index_byte_offset;
            accum_tri = 0;
        }
        accum_tri += u32::from(entry.tri_count);
    }
    if accum_tri != 0 {
        flushes.push(SmodelRigidFlush {
            index_byte_offset: accum_byte,
            tri_count: accum_tri,
            entry_start: entry_start as u32,
            entry_count: (run.len() - entry_start) as u32,
        });
    }
    flushes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct XModelRigidFlush {
    pub index_byte_offset: u32,
    pub tri_count: u32,

    pub entry_start: u32,
    pub entry_count: u32,
}

pub fn smodel_rigid_list_step(
    entries: &[GfxXModelRigidEntry],
    cur: usize,
    setup_ok: bool,
) -> SmodelRigidListStep {
    let end = entries.len();
    debug_assert!(cur < end);
    let key = entries[cur].packed_key;
    let mut next = cur + 1;
    while next < end && entries[next].packed_key == key {
        next += 1;
    }
    SmodelRigidListStep {
        cur: next,
        more: next != end,
        consumed: setup_ok,
    }
}

pub fn tess_xmodel_rigid_draw_surf_lighting(
    run: &[GfxXModelRigidEntry],
    tech_type_lit: bool,
) -> Vec<XModelRigidFlush> {
    let mut flushes = Vec::new();
    if run.is_empty() {
        return flushes;
    }
    let mut accum_byte = 0;
    let mut accum_tri = 0u32;
    let mut entry_start = 0usize;
    let mut lighting = 0u32;
    for (entry_index, entry) in run.iter().enumerate() {
        if tech_type_lit && entry.lighting_handle != lighting {
            if accum_tri != 0 {
                flushes.push(XModelRigidFlush {
                    index_byte_offset: accum_byte,
                    tri_count: accum_tri,
                    entry_start: entry_start as u32,
                    entry_count: (entry_index - entry_start) as u32,
                });
                accum_tri = 0;
                entry_start = entry_index;
            }
            lighting = entry.lighting_handle;
        }
        if !xmodel_rigid_index_run_continues(accum_byte, accum_tri, entry) {
            if accum_tri != 0 {
                flushes.push(XModelRigidFlush {
                    index_byte_offset: accum_byte,
                    tri_count: accum_tri,
                    entry_start: entry_start as u32,
                    entry_count: (entry_index - entry_start) as u32,
                });
                entry_start = entry_index;
            }
            accum_byte = entry.index_byte_offset;
            accum_tri = 0;
        }
        accum_tri += u32::from(entry.tri_count);
    }
    if accum_tri != 0 {
        flushes.push(XModelRigidFlush {
            index_byte_offset: accum_byte,
            tri_count: accum_tri,
            entry_start: entry_start as u32,
            entry_count: (run.len() - entry_start) as u32,
        });
    }
    flushes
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
    entries: &[GfxTrianglesListEntry],
    mut sort_key_run_ends: impl FnMut(u32, u32) -> bool,
) -> Vec<TrianglesListFlush> {
    let mut flushes = Vec::new();
    let mut iter = entries.iter();
    let Some(first) = iter.next() else {
        return flushes;
    };

    let mut base_index = first.base_index;
    let mut tri_count = u32::from(first.tri_count);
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
            tri_count += u32::from(next.tri_count);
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
        tri_count = u32::from(next.tri_count);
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
