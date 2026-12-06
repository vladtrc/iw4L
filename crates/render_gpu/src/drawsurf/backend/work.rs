use super::tess_list::{
    SmodelRigidFlush, TrianglesListFlush,
    tess_triangles_list_generic,
};
use render_frame::ShadowGeometryStreams;

#[derive(Clone, Debug, Default)]
pub struct ShadowDrawListWork {
    pub world_flushes: Vec<TrianglesListFlush>,
    pub smodel_skinned_flushes: Vec<SmodelRigidFlush>,
}

// Shadow submission consumes each geometry stream independently. Group
// adjacent equal setup keys and retain absolute entry offsets for provenance.
fn group_runs<T, F>(
    entries: &[T],
    key: impl Fn(&T) -> u32,
    mut flush: impl FnMut(&[T], u32) -> Vec<F>,
) -> Vec<F> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < entries.len() {
        let setup = key(&entries[start]);
        let mut end = start + 1;
        while end < entries.len() && key(&entries[end]) == setup {
            end += 1;
        }
        out.extend(flush(&entries[start..end], start as u32));
        start = end;
    }
    out
}

pub fn draw_surf_list_work_shadow(lists: &ShadowGeometryStreams) -> ShadowDrawListWork {
    let world_flushes = group_runs(&lists.world, |e| e.sort_key, |run, base| {
        let mut rows = tess_triangles_list_generic(run, |_, _| false);
        for row in &mut rows {
            row.entry_start += base;
        }
        rows
    });
    let smodel_skinned_flushes = group_runs(&lists.smodel_skinned, |e| e.setup_key, |run, base| {
        let mut rows = Vec::<SmodelRigidFlush>::new();
        let mut end = None;
        for (i, entry) in run.iter().enumerate() {
            if end == Some(entry.index_start) && let Some(row) = rows.last_mut() {
                row.entry_count += 1;
            } else {
                rows.push(SmodelRigidFlush { entry_start: base + i as u32, entry_count: 1 });
            }
            end = Some(entry.index_start + entry.index_count);
        }
        rows
    });
    ShadowDrawListWork {
        world_flushes,
        smodel_skinned_flushes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use render_frame::ShadowWorldSpan;

    #[test]
    fn shadow_flushes_keep_absolute_provenance_and_setup_boundaries() {
        let mut lists = ShadowGeometryStreams::default();
        for (sort_key, base_index) in [(1, 0), (1, 3), (2, 6), (2, 12)] {
            lists.world.push(ShadowWorldSpan {
                sort_key, base_index, tri_count: 1, first_vertex: 0, vertex_count: 32,
            });
        }
        let rows = draw_surf_list_work_shadow(&lists).world_flushes;
        assert_eq!(rows.iter().map(|r| (r.entry_start, r.entry_count, r.base_index, r.tri_count)).collect::<Vec<_>>(),
            [(0, 2, 0, 2), (2, 1, 6, 1), (3, 1, 12, 1)]);
    }
}
