pub(crate) const CELL_VISIT_FIRST: u32 = 0;
pub(crate) const CELL_VISIT_FRUSTUM: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CellVisit {
    pub visit: u32,
    pub cell: u32,
    pub plane_count: u8,
    pub plane_begin: u8,
}

#[derive(Clone, Copy)]
pub(crate) struct PendingDobj {
    pub scene_dobj: u32,
    pub cell: u16,
}

#[derive(Default)]
pub(crate) struct CellVisits {
    pub cells: Vec<CellVisit>,
    pub pending: Vec<PendingDobj>,
}

#[must_use]
pub fn admitted_cell_indices(words: &[u32], cell_count: usize) -> Vec<u32> {
    let mut out = Vec::new();
    for (wi, &word) in words.iter().enumerate() {
        let mut w = word;
        while w != 0 {
            let bit = w.trailing_zeros();
            let cell = wi * 32 + bit as usize;
            w &= w.wrapping_sub(1);
            if cell < cell_count {
                out.push(cell as u32);
            }
        }
    }
    out
}

pub fn prepare_cell_visits(frontend: &mut crate::RenderFrontendState) {
    collect_cell_visits(&frontend.dpvs_frame_visibility, &mut frontend.cell_visits.cells);
}

fn collect_cell_visits(stats: &super::cull::DpvsFrameVisibility, cells: &mut Vec<CellVisit>) {
    cells.clear();
    let frustum_n = u8::try_from(stats.frustum_planes.len()).unwrap_or(u8::MAX);
    let visits = &stats.cell_clip_visits;
    if !visits.is_empty() && visits.len() <= CELL_VISIT_BUDGET {
        for (index, (cell, clip)) in visits.iter().enumerate() {
            let cell_index = *cell as usize;
            let visible = cell_index < stats.cell_vis_count
                && stats
                    .cell_vis
                    .get(cell_index / 32)
                    .is_some_and(|word| word & (1 << (cell_index % 32)) != 0);
            if !visible || clip.plane_count == 0 {
                continue;
            }
            let cmd = CellVisit {
                visit: index as u32 + 1,
                cell: *cell,
                plane_count: clip.plane_count,
                plane_begin: clip.frustum_plane_count,
            };
            cells.push(cmd);
        }
        return;
    }
    for cell in admitted_cell_indices(&stats.cell_vis, stats.cell_vis_count) {
        let first = stats
            .cell_clips
            .get(cell as usize)
            .filter(|c| c.plane_count > 0 && visits.is_empty());
        let cmd = match first {
            Some(c) => CellVisit {
                visit: CELL_VISIT_FIRST,
                cell,
                plane_count: c.plane_count,
                plane_begin: c.frustum_plane_count,
            },
            None => CellVisit {
                visit: CELL_VISIT_FRUSTUM,
                cell,
                plane_count: frustum_n,
                plane_begin: frustum_n,
            },
        };
        cells.push(cmd);
    }
}

const CELL_VISIT_BUDGET: usize = 480;


#[cfg(test)]
mod tests {
    use super::*;
    use dpvs_iw4::CellClipPlanes;

    #[test]
    fn portal_visits_keep_order_and_filter_rejected_cells() {
        let clip = CellClipPlanes { plane_count: 5, frustum_plane_count: 3, ..CellClipPlanes::EMPTY };
        let mut stats = super::super::cull::DpvsFrameVisibility {
            cell_vis: vec![0b101],
            cell_vis_count: 3,
            frustum_planes: vec![[0.0; 4]; 4],
            cell_clip_visits: vec![(2, clip), (1, clip), (0, clip), (2, clip)],
            ..Default::default()
        };
        let mut rows = Vec::new();
        collect_cell_visits(&stats, &mut rows);
        assert_eq!(rows.iter().map(|v| (v.cell, v.visit)).collect::<Vec<_>>(),
            [(2, 1), (0, 3), (2, 4)]);
        assert!(rows.iter().all(|v| v.plane_count == 5 && v.plane_begin == 3));

        // Over-budget portal traversal falls back to root frustum once per cell.
        stats.cell_clip_visits.resize(CELL_VISIT_BUDGET + 1, (2, clip));
        collect_cell_visits(&stats, &mut rows);
        assert_eq!(rows.iter().map(|v| (v.cell, v.visit)).collect::<Vec<_>>(),
            [(0, CELL_VISIT_FRUSTUM), (2, CELL_VISIT_FRUSTUM)]);
        assert!(rows.iter().all(|v| v.plane_count == 4 && v.plane_begin == 4));
    }
}
