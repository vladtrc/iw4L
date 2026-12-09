use dpvs_iw4::marks::{
    FX_MARK_HANDLE_NONE, FX_MARKS_ACTIVE_LIMIT, FX_MARKS_INIT_ALLOCED_COUNT, FX_MARKS_LIMIT,
    FX_POINT_GROUP_CHAIN_NONE, FX_POINT_GROUP_LIMIT, FX_POINT_GROUP_NEXT_NONE,
    FX_TRI_GROUP_CHAIN_NONE, FX_TRI_GROUP_LIMIT, FX_TRI_GROUP_NEXT_NONE, FxAllocMarkRequest,
    FxMarkConstructed, FxMarkStagingPoint, FxMarkStagingTri, FxPointGroup, FxTriGroup,
    GFX_MARK_MESH_VERTEX_STRIDE, GfxMarkMeshBudget, add_mark_mesh_draw_surf,
    alloc_and_construct_mark, copy_mark_points, copy_mark_tris, generate_mark_verts_begin,
    impact_mark_models_generate, impact_mark_outer_gate, init_mark_next_handle,
    init_point_next_slot, init_tri_next_slot, mark_context_is_world_list, mark_contexts_equal,
    mark_point_groups_for_count, mark_tri_groups_for_staging, pack_mark_world_vertex,
};
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct FxMarksSystemHost {
    first_free: u16,

    next: Vec<u16>,
    live: u32,

    alloced: u32,
    constructed: Vec<Option<FxMarkConstructed>>,
    allocation_order: VecDeque<u16>,

    material_names: Vec<Option<String>>,
    material_asset_ids: Vec<Option<usize>>,
    tri_first: u32,
    tri_next: Vec<u32>,
    tri_groups: Vec<FxTriGroup>,
    point_first: u32,
    point_next: Vec<u32>,
    point_groups: Vec<FxPointGroup>,

    world_mesh: Option<Arc<GfxMarkMesh>>,
    pub no_marks: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GfxMarkMeshSurf {
    pub index_start: u32,
    pub index_count: u32,
    pub mark_slot: u16,

    pub context: [u8; 7],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GfxMarkMesh {
    pub budget: GfxMarkMeshBudget,
    pub packed: Arc<Vec<[u8; GFX_MARK_MESH_VERTEX_STRIDE]>>,
    pub indices: Vec<u16>,
    pub surfs: Vec<GfxMarkMeshSurf>,
}

#[derive(Clone, Copy, Debug)]
pub struct MarkReceiverEnable {
    pub fx_marks: bool,
    pub fx_marks_ents: bool,
    pub fx_marks_smodels: bool,
}

impl Default for MarkReceiverEnable {
    fn default() -> Self {
        Self {
            fx_marks: true,
            fx_marks_ents: true,
            fx_marks_smodels: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct MarkImpactRequest {
    pub skip_world: bool,
    pub receivers: MarkReceiverEnable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MarkImpactResult {
    pub entered: bool,
    pub against_world: bool,
    pub against_models: bool,
}

impl FxMarksSystemHost {
    pub fn init() -> Self {
        let n = FX_MARKS_LIMIT as usize;
        let mut next = vec![FX_MARK_HANDLE_NONE; n];
        for slot in 0..FX_MARKS_LIMIT {
            next[slot as usize] = init_mark_next_handle(slot);
        }
        let mut tri_next = vec![FX_TRI_GROUP_NEXT_NONE; FX_TRI_GROUP_LIMIT as usize];
        for slot in 0..FX_TRI_GROUP_LIMIT {
            tri_next[slot as usize] = init_tri_next_slot(slot);
        }
        let mut point_next = vec![FX_POINT_GROUP_NEXT_NONE; FX_POINT_GROUP_LIMIT as usize];
        for slot in 0..FX_POINT_GROUP_LIMIT {
            point_next[slot as usize] = init_point_next_slot(slot);
        }
        Self {
            first_free: 0,
            next,
            live: 0,
            alloced: FX_MARKS_INIT_ALLOCED_COUNT,
            constructed: vec![None; n],
            allocation_order: VecDeque::new(),
            material_names: vec![None; n],
            material_asset_ids: vec![None; n],
            tri_first: 1,
            tri_next,
            tri_groups: vec![FxTriGroup::ZERO; FX_TRI_GROUP_LIMIT as usize],
            point_first: 1,
            point_next,
            point_groups: vec![FxPointGroup::ZERO; FX_POINT_GROUP_LIMIT as usize],
            world_mesh: None,
            no_marks: false,
        }
    }

    pub fn live_count(&self) -> u32 {
        self.live
    }

    pub fn alloced_count(&self) -> u32 {
        self.alloced
    }

    pub fn first_free_handle(&self) -> u16 {
        self.first_free
    }

    pub fn tri_first_free(&self) -> u32 {
        self.tri_first
    }

    pub fn point_first_free(&self) -> u32 {
        self.point_first
    }

    pub fn alloc_mark_from_go_callback(
        &mut self,
        req: FxAllocMarkRequest,
        staging_tris: &[FxMarkStagingTri],
        staging_points: &[FxMarkStagingPoint],
    ) -> Option<u16> {
        if alloc_and_construct_mark(&req, 0, 0).is_err() {
            return None;
        }
        if (staging_tris.len() as u32) < req.tri_count
            || (staging_points.len() as u32) < req.point_count
        {
            return None;
        }
        let tris = &staging_tris[..req.tri_count as usize];
        let points = &staging_points[..req.point_count as usize];
        let needed_tris = mark_tri_groups_for_staging(tris);
        let needed_points = mark_point_groups_for_count(req.point_count);
        if needed_tris == 0 || needed_points == 0 {
            return None;
        }
        // The pool is fixed: make room by recycling the oldest mark.
        while self.live >= FX_MARKS_ACTIVE_LIMIT
            || self.first_free == FX_MARK_HANDLE_NONE
            || self.free_tri_groups() < needed_tris
            || self.free_point_groups() < needed_points
        {
            let oldest = self.allocation_order.pop_front()?;
            self.release_mark(oldest);
        }
        let tri_head = self.pop_tri_chain(needed_tris)?;
        let point_head = self.pop_point_chain(needed_points)?;
        let copied_tri = copy_mark_tris(&mut self.tri_groups, tri_head, tris);
        let copied_point = copy_mark_points(&mut self.point_groups, point_head, points);
        if copied_tri != req.tri_count || copied_point != req.point_count {
            return None;
        }
        let mark = alloc_and_construct_mark(&req, tri_head, point_head).ok()?;
        let handle = self.first_free;
        self.first_free = self.next[handle as usize];
        if mark_context_is_world_list(mark.context as u8) || mark.context as u8 == 4 {
            self.world_mesh = None;
        }
        self.constructed[handle as usize] = Some(mark);
        self.allocation_order.push_back(handle);
        self.live = self.live.saturating_add(1);
        self.alloced = self.alloced.saturating_add(1);
        Some(handle)
    }

    pub fn set_material_name(&mut self, handle: u16, name: Option<&str>) {
        if let Some(slot) = self.material_names.get_mut(handle as usize) {
            *slot = name.filter(|n| !n.is_empty()).map(str::to_owned);
        }
    }

    pub fn material_name(&self, handle: u16) -> Option<&str> {
        self.material_names
            .get(handle as usize)
            .and_then(|n| n.as_deref())
    }

    pub fn set_material_asset_id(&mut self, handle: u16, asset_id: Option<usize>) {
        if let Some(slot) = self.material_asset_ids.get_mut(handle as usize) {
            *slot = asset_id;
        }
    }

    pub fn material_asset_id(&self, handle: u16) -> Option<usize> {
        self.material_asset_ids
            .get(handle as usize)
            .copied()
            .flatten()
    }

    pub fn tri_group(&self, slot: u16) -> Option<&FxTriGroup> {
        self.tri_groups.get(slot as usize)
    }

    pub fn point_group(&self, slot: u16) -> Option<&FxPointGroup> {
        self.point_groups.get(slot as usize)
    }

    fn pop_tri_chain(&mut self, n: u32) -> Option<u16> {
        if n == 0 {
            return None;
        }
        let saved = self.tri_first;
        let mut popped = Vec::with_capacity(n as usize);
        let mut remaining = n;
        while remaining > 0 {
            let slot = self.tri_first as usize;
            if slot >= self.tri_next.len() {
                self.tri_first = saved;
                return None;
            }
            popped.push(self.tri_first as u16);
            self.tri_first = self.tri_next[slot];
            remaining -= 1;
        }
        let mut prev = FX_TRI_GROUP_CHAIN_NONE;
        for &slot in &popped {
            self.tri_groups[slot as usize] = FxTriGroup::ZERO;
            self.tri_groups[slot as usize].next = prev;
            prev = slot;
        }
        Some(prev)
    }

    fn pop_point_chain(&mut self, n: u32) -> Option<u16> {
        if n == 0 {
            return None;
        }
        let saved = self.point_first;
        let mut popped = Vec::with_capacity(n as usize);
        let mut remaining = n;
        while remaining > 0 {
            let slot = self.point_first as usize;
            if slot >= self.point_next.len() {
                self.point_first = saved;
                return None;
            }
            popped.push(self.point_first as u16);
            self.point_first = self.point_next[slot];
            remaining -= 1;
        }
        let mut prev = FX_POINT_GROUP_CHAIN_NONE;
        for &slot in &popped {
            self.point_groups[slot as usize] = FxPointGroup::ZERO;
            self.point_groups[slot as usize].next = prev;
            prev = slot;
        }
        Some(prev)
    }

    pub fn constructed(&self, handle: u16) -> Option<&FxMarkConstructed> {
        self.constructed
            .get(handle as usize)
            .and_then(|m| m.as_ref())
    }

    pub fn hide_glass_marks(&mut self, piece: u16) -> u32 {
        let mut hidden = 0u32;
        for slot in 0..self.constructed.len() {
            let Some(mark) = self.constructed[slot] else {
                continue;
            };
            if mark.context as u8 != 4 || (mark.context >> 16) as u16 != piece {
                continue;
            }
            self.release_mark(slot as u16);
            self.allocation_order
                .retain(|&handle| handle != slot as u16);
            hidden = hidden.saturating_add(1);
        }
        hidden
    }

    fn release_mark(&mut self, handle: u16) {
        let Some(mark) = self.constructed[handle as usize].take() else {
            return;
        };
        if mark_context_is_world_list(mark.context as u8) || mark.context as u8 == 4 {
            self.world_mesh = None;
        }
        self.recycle_tri_chain(mark.tris);
        self.recycle_point_chain(mark.points);
        self.material_names[handle as usize] = None;
        self.material_asset_ids[handle as usize] = None;
        self.next[handle as usize] = self.first_free;
        self.first_free = handle;
        self.live -= 1;
    }

    fn free_tri_groups(&self) -> u32 {
        let mut count = 0;
        let mut slot = self.tri_first;
        while slot != FX_TRI_GROUP_NEXT_NONE {
            count += 1;
            slot = self.tri_next[slot as usize];
        }
        count
    }

    fn free_point_groups(&self) -> u32 {
        let mut count = 0;
        let mut slot = self.point_first;
        while slot != FX_POINT_GROUP_NEXT_NONE {
            count += 1;
            slot = self.point_next[slot as usize];
        }
        count
    }

    fn recycle_tri_chain(&mut self, mut head: u16) {
        while head != FX_TRI_GROUP_CHAIN_NONE {
            let slot = head as usize;
            if slot >= self.tri_groups.len() {
                break;
            }
            let next = self.tri_groups[slot].next;
            self.tri_groups[slot] = FxTriGroup::ZERO;
            self.tri_next[slot] = self.tri_first;
            self.tri_first = head as u32;
            head = next;
        }
    }

    fn recycle_point_chain(&mut self, mut head: u16) {
        while head != FX_POINT_GROUP_CHAIN_NONE {
            let slot = head as usize;
            if slot >= self.point_groups.len() {
                break;
            }
            let next = self.point_groups[slot].next;
            self.point_groups[slot] = FxPointGroup::ZERO;
            self.point_next[slot] = self.point_first;
            self.point_first = head as u32;
            head = next;
        }
    }

    pub fn cached_world_mark_mesh(&mut self) -> Arc<GfxMarkMesh> {
        if let Some(mesh) = &self.world_mesh {
            return Arc::clone(mesh);
        }
        let mesh = Arc::new(self.generate_world_mark_verts());
        self.world_mesh = Some(Arc::clone(&mesh));
        mesh
    }

    pub fn generate_world_mark_verts(&self) -> GfxMarkMesh {
        let mut mesh = GfxMarkMesh::default();
        for slot in 0..FX_MARKS_LIMIT {
            let Some(mark) = self.constructed[slot as usize] else {
                continue;
            };
            if !mark_context_is_world_list(mark.context as u8) && mark.context as u8 != 4 {
                continue;
            }
            if self
                .emit_one_world_mark(&mut mesh, slot as u16, mark, &|point| point)
                .is_err()
            {
                break;
            }
        }
        mesh
    }

    pub fn append_model_mark(
        &self,
        mesh: &mut GfxMarkMesh,
        slot: u16,
        origin: [f32; 3],
        tex_coord_axis: [f32; 3],
        transform_point: &dyn Fn(FxMarkStagingPoint) -> FxMarkStagingPoint,
    ) -> Result<(), &'static str> {
        let Some(mut mark) = self.constructed(slot).copied() else {
            return Ok(());
        };
        mark.origin = origin;
        mark.tex_coord_axis = tex_coord_axis;
        self.emit_one_world_mark(mesh, slot, mark, transform_point)
    }

    fn emit_one_world_mark(
        &self,
        mesh: &mut GfxMarkMesh,
        mark_slot: u16,
        mark: FxMarkConstructed,
        transform_point: &dyn Fn(FxMarkStagingPoint) -> FxMarkStagingPoint,
    ) -> Result<(), &'static str> {
        let (base_vert, _) =
            generate_mark_verts_begin(&mut mesh.budget, mark.point_count, mark.tri_count)?;
        let packed = Arc::make_mut(&mut mesh.packed);
        packed.resize(
            mesh.budget.vert_n as usize,
            [0u8; GFX_MARK_MESH_VERTEX_STRIDE],
        );
        let mut remaining_pts = mark.point_count.max(0) as u16;
        let mut pt_handle = mark.points;
        let mut out_i = base_vert as usize;
        while remaining_pts > 0 {
            let Some(group) = self.point_group(pt_handle) else {
                break;
            };
            let take = remaining_pts.min(2);
            for k in 0..take {
                let pt = transform_point(group.points[k as usize]);
                if let Some(row) = packed.get_mut(out_i) {
                    let pack = if matches!(mark.context as u8, 0 | 2) {
                        pack_mark_world_vertex
                    } else {
                        dpvs_iw4::marks::pack_mark_model_vertex
                    };
                    *row = pack(
                        &pt,
                        mark.origin,
                        mark.radius,
                        mark.tex_coord_axis,
                        mark.native_color,
                    );
                }
                out_i += 1;
            }
            remaining_pts -= take;
            if group.next == FX_POINT_GROUP_CHAIN_NONE {
                break;
            }
            pt_handle = group.next;
        }

        let mut remaining_tri = mark.tri_count;
        let mut tri_handle = mark.tris;
        let mut cur_context: Option<[u8; 7]> = None;
        let mut batch_index_count: u32 = 0;
        let mut batch_index_start = mesh.indices.len() as u32;
        while remaining_tri > 0 {
            let Some(group) = self.tri_group(tri_handle) else {
                break;
            };
            let n = remaining_tri.min(group.tri_count);
            if let Some(ctx) = cur_context
                && !mark_contexts_equal(&ctx, &group.context)
                && batch_index_count != 0
            {
                let _ = add_mark_mesh_draw_surf(&mut mesh.budget, batch_index_count);
                mesh.surfs.push(GfxMarkMeshSurf {
                    index_start: batch_index_start,
                    index_count: batch_index_count,
                    mark_slot,
                    context: ctx,
                });
                batch_index_start = mesh.indices.len() as u32;
                batch_index_count = 0;
            }
            cur_context = Some(group.context);
            for t in 0..n {
                let idx = group.indices[t as usize];
                for c in 0..3 {
                    mesh.indices.push(base_vert.wrapping_add(idx[c as usize]));
                }
                batch_index_count = batch_index_count.saturating_add(3);
            }
            remaining_tri -= n;
            if group.next == FX_TRI_GROUP_CHAIN_NONE {
                break;
            }
            tri_handle = group.next;
        }
        let _ = add_mark_mesh_draw_surf(&mut mesh.budget, batch_index_count);
        mesh.surfs.push(GfxMarkMeshSurf {
            index_start: batch_index_start,
            index_count: batch_index_count,
            mark_slot,
            context: cur_context.unwrap_or([0; 7]),
        });
        Ok(())
    }

    pub fn impact_mark(&self, req: MarkImpactRequest) -> MarkImpactResult {
        if !impact_mark_outer_gate(req.receivers.fx_marks, self.no_marks) {
            return MarkImpactResult {
                entered: false,
                against_world: false,
                against_models: false,
            };
        }

        MarkImpactResult {
            entered: true,
            against_world: !req.skip_world,
            against_models: impact_mark_models_generate(
                req.receivers.fx_marks_ents,
                req.receivers.fx_marks_smodels,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_asset_id_tracks_slot_and_clears_on_release() {
        let mut marks = FxMarksSystemHost::init();
        let req = FxAllocMarkRequest {
            any_marks: true,
            tri_count: 1,
            point_count: 3,
            origin: [0.0; 3],
            radius: 2.0,
            tex_coord_axis: [0.0, 1.0, 0.0],
            native_color: 0xffff_ffff,
            material: 0,
            frame_count: 1,
            first_tri_context: 0,
        };
        let tris = [FxMarkStagingTri {
            indices: [0, 1, 2],
            context: [0; 7],
            ..FxMarkStagingTri::ZERO
        }];
        let points = [
            FxMarkStagingPoint {
                xyz: [0.0, 0.0, 0.0],
                lmap_coord: [0.0; 2],
                normal: [0.0, 0.0, 1.0],
            },
            FxMarkStagingPoint {
                xyz: [1.0, 0.0, 0.0],
                lmap_coord: [0.0; 2],
                normal: [0.0, 0.0, 1.0],
            },
            FxMarkStagingPoint {
                xyz: [0.0, 1.0, 0.0],
                lmap_coord: [0.0; 2],
                normal: [0.0, 0.0, 1.0],
            },
        ];
        let handle = marks
            .alloc_mark_from_go_callback(req, &tris, &points)
            .expect("mark allocated");
        marks.set_material_name(handle, Some("wc/gfx_impact_metal02"));
        marks.set_material_asset_id(handle, Some(3835));
        assert_eq!(marks.material_name(handle), Some("wc/gfx_impact_metal02"));
        assert_eq!(marks.material_asset_id(handle), Some(3835));

        marks.release_mark(handle);
        assert_eq!(marks.material_name(handle), None);
        assert_eq!(marks.material_asset_id(handle), None);
    }
}
