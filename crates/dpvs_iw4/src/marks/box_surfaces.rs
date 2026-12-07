use crate::{
    AabbNodeView, AabbSphereBits, DpvsPlanes, aabb_tree_set_sorted_span_bits, msb_iter,
    words_for_bits,
};

#[derive(Clone, Copy, Debug)]
pub struct MarkCellAabbTree<'a> {
    pub nodes: &'a [AabbNodeView],
    pub smodel_indexes: &'a [u16],
}

pub struct MarkBoxSurfaces<'a> {
    pub planes: DpvsPlanes<'a>,
    pub origin: [f32; 3],
    pub radius: f32,
    pub trees: &'a [MarkCellAabbTree<'a>],
    pub surf_bits: &'a mut [u32],
    pub surf_bit_count: u32,
    pub smodel_bits: Option<&'a mut [u32]>,
    pub smodel_bit_count: u32,
    pub cell_bits: &'a mut [u32],
}

pub fn mark_box_surfaces(q: &mut MarkBoxSurfaces<'_>) {
    let cell_n = q.planes.cell_count;
    if cell_n == 0 {
        return;
    }
    for w in q.cell_bits.iter_mut() {
        *w = 0;
    }
    for w in q.surf_bits.iter_mut() {
        *w = 0;
    }
    if let Some(bits) = q.smodel_bits.as_mut() {
        for w in bits.iter_mut() {
            *w = 0;
        }
    }
    q
        .planes
        .cells_overlapping_sphere(q.origin, q.radius, q.cell_bits);
    let radius_sq = q.radius * q.radius;
    let origin = q.origin;
    let surf_bit_count = q.surf_bit_count;
    let smodel_bit_count = q.smodel_bit_count;
    for cell in msb_iter(q.cell_bits, cell_n as usize) {
        let Some(tree) = q.trees.get(cell) else {
            continue;
        };
        let mut span = AabbSphereBits {
            nodes: tree.nodes,
            origin,
            radius_sq,
            surf_bits: q.surf_bits,
            surf_bit_count,
            smodel_indexes: tree.smodel_indexes,
            smodel_bits: q.smodel_bits.as_deref_mut(),
            smodel_bit_count,
        };
        aabb_tree_set_sorted_span_bits(&mut span);
    }

}

#[inline]
pub fn mark_box_surfaces_words(count: u32) -> usize {
    words_for_bits(count as usize)
}
