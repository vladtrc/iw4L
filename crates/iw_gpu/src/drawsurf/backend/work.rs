use super::tess_list::{SmodelRigidFlush, TrianglesListFlush, tess_triangles_list_generic};
use crate::contracts::ShadowGeometryStreams;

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
    let world_flushes = group_runs(
        &lists.world,
        |e| e.sort_key,
        |run, base| {
            let mut rows = tess_triangles_list_generic(run, |_, _| false);
            for row in &mut rows {
                row.entry_start += base;
            }
            rows
        },
    );
    ShadowDrawListWork {
        world_flushes,
        smodel_skinned_flushes: group_shadow_skinned(&lists.smodel_skinned),
    }
}

pub(crate) fn group_shadow_skinned(
    entries: &[crate::contracts::ShadowModelSpan],
) -> Vec<SmodelRigidFlush> {
    let mut rows = Vec::<SmodelRigidFlush>::new();
    let mut previous = None;
    for (i, entry) in entries.iter().enumerate() {
        if previous == Some((entry.setup_key, entry.index_start))
            && let Some(row) = rows.last_mut()
        {
            row.entry_count += 1;
        } else {
            rows.push(SmodelRigidFlush {
                entry_start: i as u32,
                entry_count: 1,
            });
        }
        previous = Some((entry.setup_key, entry.index_start + entry.index_count));
    }
    rows
}
