use std::collections::HashMap;
use std::sync::Arc;

use asset_iw4::size as sz;
use fastfile_iw4::{ClipMapGeometry, Ptr, ZonePtr, ZoneStream};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipBrush {
    pub planes: Vec<[f32; 4]>,
    pub contents: u32,

    pub plane_surface_flags: Vec<u32>,

    pub glass_encoded: u16,
}

pub use clipmap_iw4::{ClipLeaf as ClipBspLeaf, ClipNode as ClipBspNode};

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipCmodel {
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
    pub radius: f32,
    pub first_brush: u32,
    pub num_brushes: u16,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ClipMapMaterial {
    pub name: String,
    pub source_surface_flags: u32,
    pub surface_flags: u32,
    pub content_flags: u32,
}

pub const COLLISION_ADAPTER_VERSION: u32 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CollisionCoverage {
    #[default]
    Unvalidated,
    Complete,
}

#[derive(Clone, Debug, Default)]
pub struct ClipCollision {
    pub source_family: Option<asset_core::FamilyId>,
    pub coverage: CollisionCoverage,
    pub brushes: Vec<ClipBrush>,

    pub nodes: Vec<ClipBspNode>,
    pub leaves: Vec<ClipBspLeaf>,
    pub leafbrushes: Vec<u16>,

    /// The mesh tables, shared with every other owner of this collision
    /// instead of copied into each of them.
    pub mesh: std::sync::Arc<clipmap_iw4::ClipMeshTables>,

    pub tri_material_index: Vec<u16>,

    pub materials: Vec<ClipMapMaterial>,

    pub cmodels: Vec<ClipCmodel>,

    pub trigger_models: Vec<Vec<crate::MapTriggerHull>>,

    pub static_models: Vec<ClipPlacedStaticModel>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ClipPlacedStaticModel {
    pub index: u32,
    pub name: String,
    pub model: clipmap_iw4::ClipStaticModel,
}

#[derive(Clone, Debug, Default)]
pub struct XModelCollCatalog {
    models: Vec<Arc<CapturedXModelColl>>,
    by_slot: HashMap<(u8, u32), usize>,
}

#[derive(Clone, Debug)]
pub struct CapturedXModelColl {
    pub name: String,
    pub coll: clipmap_iw4::XModelColl,
}

impl XModelCollCatalog {
    pub fn insert(&mut self, stream: &ZoneStream<'_>, slot: Ptr, insert_slot: Option<Ptr>) {
        let Some(g) = stream.xmodel() else {
            return;
        };
        self.insert_geometry(stream, slot, insert_slot, g);
    }

    pub fn insert_geometry(
        &mut self,
        stream: &ZoneStream<'_>,
        slot: Ptr,
        insert_slot: Option<Ptr>,
        g: fastfile_iw4::XModelGeometry,
    ) {
        let name = g
            .name
            .and_then(|p| stream.cstr(p).ok())
            .unwrap_or("")
            .to_owned();
        let surfs = match g.coll_surfs {
            Some(arr) => read_xmodel_coll_surfs(stream, arr, g.num_coll_surfs.max(0) as usize),
            None => Vec::new(),
        };
        let captured = Arc::new(CapturedXModelColl {
            name,
            coll: clipmap_iw4::XModelColl {
                coll_lod: g.coll_lod,
                contents: g.contents,
                surfs,
            },
        });
        let idx = self.models.len();
        self.models.push(Arc::clone(&captured));
        self.by_slot.insert((slot.block, slot.offset), idx);
        if let Some(ins) = insert_slot {
            self.by_slot.insert((ins.block, ins.offset), idx);
        }
    }

    pub fn alias(&mut self, slot: Ptr, target: Ptr) {
        if let Some(&idx) = self.by_slot.get(&(target.block, target.offset)) {
            self.by_slot.insert((slot.block, slot.offset), idx);
        }
    }

    pub fn insert_captured(
        &mut self,
        slot: asset_material::AssetPointerIdentity,
        insert_slot: Option<asset_material::AssetPointerIdentity>,
        name: String,
        coll: clipmap_iw4::XModelColl,
    ) {
        let idx = self.models.len();
        self.models
            .push(Arc::new(CapturedXModelColl { name, coll }));
        self.by_slot.insert((slot.block, slot.offset), idx);
        if let Some(slot) = insert_slot {
            self.by_slot.insert((slot.block, slot.offset), idx);
        }
    }

    pub fn alias_captured(
        &mut self,
        slot: asset_material::AssetPointerIdentity,
        target: asset_material::AssetPointerIdentity,
    ) {
        if let Some(&idx) = self.by_slot.get(&(target.block, target.offset)) {
            self.by_slot.insert((slot.block, slot.offset), idx);
        }
    }

    fn get(&self, slot: Ptr) -> Option<&CapturedXModelColl> {
        self.get_at(slot.block, slot.offset)
    }

    pub fn get_at(&self, block: u8, offset: u32) -> Option<&CapturedXModelColl> {
        let i = *self.by_slot.get(&(block, offset))?;
        self.models.get(i).map(|a| a.as_ref())
    }
}

pub const MASK_PLAYER_SOLID: u32 = 0x0281_0011;

impl clipmap_iw4::BrushView for ClipBrush {
    fn planes(&self) -> &[[f32; 4]] {
        &self.planes
    }
    fn contents(&self) -> u32 {
        self.contents
    }
    fn plane_surface_flags(&self) -> &[u32] {
        &self.plane_surface_flags
    }
    fn glass_encoded(&self) -> u16 {
        self.glass_encoded
    }
}

impl ClipCollision {
    pub fn clear_playerclip_opening(&mut self, region: crate::WorldRegion) -> usize {
        const PLAYERCLIP: u32 = 0x10000;
        let mut changed = 0;
        for brush in &mut self.brushes {
            if brush.contents & PLAYERCLIP == 0 {
                continue;
            }
            let disjoint = brush.planes.iter().any(|plane| {
                let low: f32 = (0..3)
                    .map(|axis| {
                        plane[axis]
                            * if plane[axis] >= 0. {
                                region.min[axis]
                            } else {
                                region.max[axis]
                            }
                    })
                    .sum();
                low > plane[3] + 0.125
            });
            if !disjoint {
                brush.contents &= !PLAYERCLIP;
                changed += 1;
            }
        }
        changed
    }

    pub fn validate(&mut self, family: asset_core::FamilyId) -> Result<(), ClipCollisionError> {
        self.coverage = CollisionCoverage::Unvalidated;
        if self.source_family.is_some_and(|source| source != family) {
            return Err(ClipCollisionError::InvalidSemantics(
                "source family changed",
            ));
        }
        self.validate_references()?;
        self.source_family = Some(family);
        self.coverage = CollisionCoverage::Complete;
        Ok(())
    }

    /// Check the capture stamp and current query references before admission.
    pub fn require_complete(&self) -> Result<asset_core::FamilyId, ClipCollisionError> {
        let family = self
            .source_family
            .filter(|_| self.coverage == CollisionCoverage::Complete)
            .ok_or(ClipCollisionError::InvalidSemantics(
                "capture is not validated",
            ))?;
        self.validate_references()?;
        Ok(family)
    }

    fn validate_references(&self) -> Result<(), ClipCollisionError> {
        let invalid = || ClipCollisionError::InvalidSemantics("BSP node graph");
        let finite = |v: &[f32]| v.iter().all(|n| n.is_finite());
        let mut node_indegree = vec![0_usize; self.nodes.len()];
        for node in &self.nodes {
            if !finite(&node.plane) || node.plane[..3].iter().map(|n| n * n).sum::<f32>() < 0.5 {
                return Err(invalid());
            }
            for child in node.children {
                if child >= 0 {
                    let slot = node_indegree.get_mut(child as usize).ok_or_else(invalid)?;
                    *slot += 1;
                } else if (-1_i64 - i64::from(child)) as usize >= self.leaves.len() {
                    return Err(invalid());
                }
            }
        }
        let mut roots: std::collections::VecDeque<_> = node_indegree
            .iter()
            .enumerate()
            .filter_map(|(index, n)| (*n == 0).then_some(index))
            .collect();
        let mut visited = 0;
        while let Some(index) = roots.pop_front() {
            visited += 1;
            for child in self.nodes[index]
                .children
                .into_iter()
                .filter(|child| *child >= 0)
            {
                node_indegree[child as usize] -= 1;
                if node_indegree[child as usize] == 0 {
                    roots.push_back(child as usize);
                }
            }
        }
        if visited != self.nodes.len() {
            return Err(invalid());
        }
        let invalid = || ClipCollisionError::InvalidSemantics("brush hull");
        for brush in &self.brushes {
            if brush.planes.len() < 4
                || brush.planes.len() != brush.plane_surface_flags.len()
                || brush.planes.iter().any(|plane| {
                    !finite(plane) || plane[..3].iter().map(|n| n * n).sum::<f32>() < 0.5
                })
            {
                return Err(invalid());
            }
        }
        let invalid = || ClipCollisionError::InvalidSemantics("leaf brush references");
        if self
            .leafbrushes
            .iter()
            .any(|index| *index as usize >= self.brushes.len())
        {
            return Err(invalid());
        }
        let invalid = || ClipCollisionError::InvalidSemantics("leaf brush span");
        for leaf in &self.leaves {
            if (leaf.first_brush as usize)
                .checked_add(leaf.num_brushes as usize)
                .is_none_or(|end| end > self.leafbrushes.len())
            {
                return Err(invalid());
            }
        }
        let invalid = || ClipCollisionError::InvalidSemantics("collision model span or bounds");
        for model in &self.cmodels {
            if !finite(&model.mins)
                || !finite(&model.maxs)
                || !model.radius.is_finite()
                || model.radius < 0.0
                || (0..3).any(|axis| model.mins[axis] > model.maxs[axis])
                || (model.first_brush as usize)
                    .checked_add(model.num_brushes as usize)
                    .is_none_or(|end| end > self.leafbrushes.len())
            {
                return Err(invalid());
            }
        }
        let invalid = || ClipCollisionError::InvalidSemantics("mesh arrays");
        let mesh = &self.mesh;
        let triangles = mesh.tri_count();
        if !mesh.tri_indices.len().is_multiple_of(3) {
            return Err(ClipCollisionError::InvalidSemantics("triangle triplets"));
        }
        if mesh.verts.iter().any(|vertex| !finite(vertex)) {
            return Err(ClipCollisionError::InvalidSemantics("finite mesh vertices"));
        }
        if triangles != 0 && mesh.partitions.is_empty() {
            return Err(ClipCollisionError::InvalidSemantics(
                "mesh partitions absent",
            ));
        }
        if triangles != 0 && mesh.tri_surface_flags.len() != triangles {
            return Err(ClipCollisionError::InvalidSemantics(
                "triangle surface flags",
            ));
        }
        if triangles != 0 && mesh.tri_content_flags.len() != triangles {
            return Err(ClipCollisionError::InvalidSemantics("triangle contents"));
        }
        if !self.tri_material_index.is_empty()
            && (self.tri_material_index.len() != triangles
                || self
                    .tri_material_index
                    .iter()
                    .enumerate()
                    .any(|(tri, index)| {
                        *index as usize >= self.materials.len()
                            && mesh
                                .tri_content_flags
                                .get(tri)
                                .is_some_and(|flags| *flags != 0)
                    }))
        {
            return Err(invalid());
        }
        let invalid = || ClipCollisionError::InvalidSemantics("partition range");
        for partition in &mesh.partitions {
            let first = usize::try_from(partition.first_tri).map_err(|_| invalid())?;
            let end = first
                .checked_add(partition.tri_count as usize)
                .filter(|end| *end <= triangles)
                .ok_or_else(invalid)?;
            if (partition.first_border as usize)
                .checked_add(partition.border_count as usize)
                .is_none_or(|end| end > mesh.borders.len())
            {
                return Err(invalid());
            }
            let base = partition.first_vert_segment as usize * clipmap_iw4::VERTS_PER_SEGMENT;
            if mesh.tri_indices[first * 3..end * 3]
                .iter()
                .any(|index| base + *index as usize >= mesh.verts.len())
            {
                return Err(invalid());
            }
        }
        let invalid = || ClipCollisionError::InvalidSemantics("mesh border");
        for border in &mesh.borders {
            if !finite(&border.dist_eq)
                || !finite(&[border.z_base, border.z_slope, border.start, border.length])
                || border.length < 0.0
            {
                return Err(invalid());
            }
        }
        for leaf in &self.leaves {
            if (leaf.first_coll_aabb_index as usize)
                .checked_add(leaf.coll_aabb_count as usize)
                .is_none_or(|end| end > mesh.aabb_trees.len())
            {
                return Err(invalid());
            }
        }
        let invalid = || ClipCollisionError::InvalidSemantics("AABB roots");
        if mesh
            .aabb_roots
            .iter()
            .any(|index| *index as usize >= mesh.aabb_trees.len())
        {
            return Err(invalid());
        }
        let invalid = || ClipCollisionError::InvalidSemantics("AABB child or partition reference");
        for node in &mesh.aabb_trees {
            if !finite(&node.origin)
                || !finite(&node.half_size)
                || node.half_size.iter().any(|n| *n < 0.0)
                || (node.child_count != 0
                    && usize::try_from(node.u)
                        .ok()
                        .and_then(|first| first.checked_add(node.child_count as usize))
                        .is_none_or(|end| end > mesh.aabb_trees.len()))
                || (node.child_count == 0
                    && usize::try_from(node.u)
                        .ok()
                        .is_none_or(|index| index >= mesh.partitions.len()))
            {
                return Err(invalid());
            }
        }
        let mut indegree = vec![0_usize; mesh.aabb_trees.len()];
        for node in &mesh.aabb_trees {
            if node.child_count == 0 {
                if !self.materials.is_empty()
                    && node.material_index as usize >= self.materials.len()
                {
                    return Err(invalid());
                }
            } else {
                for (_child, indegree_entry) in indegree
                    [..node.u as usize + node.child_count as usize]
                    .iter_mut()
                    .enumerate()
                    .skip(node.u as usize)
                {
                    (*indegree_entry) += 1;
                }
            }
        }
        let mut roots: std::collections::VecDeque<_> = indegree
            .iter()
            .enumerate()
            .filter_map(|(index, n)| (*n == 0).then_some(index))
            .collect();
        let mut visited = 0;
        while let Some(index) = roots.pop_front() {
            visited += 1;
            let node = &mesh.aabb_trees[index];
            if node.child_count != 0 {
                for (child, indegree_entry) in indegree
                    [..node.u as usize + node.child_count as usize]
                    .iter_mut()
                    .enumerate()
                    .skip(node.u as usize)
                {
                    (*indegree_entry) -= 1;
                    if (*indegree_entry) == 0 {
                        roots.push_back(child);
                    }
                }
            }
        }
        if visited != mesh.aabb_trees.len() {
            return Err(ClipCollisionError::InvalidSemantics("AABB cycle"));
        }
        let mut covered = vec![false; triangles];
        let mut cover = |partition: &clipmap_iw4::ClipPartition| {
            let first = partition.first_tri as usize;
            covered[first..first + usize::from(partition.tri_count)].fill(true);
        };
        if mesh.aabb_trees.is_empty() {
            for partition in &mesh.partitions {
                cover(partition);
            }
        } else {
            // The forest includes owners outside the world BSP. Keep those
            // references separate from reachability of a particular world ray.
            let mut pending: Vec<_> = mesh
                .aabb_roots
                .iter()
                .map(|root| usize::from(*root))
                .collect();
            for leaf in &self.leaves {
                let first = usize::from(leaf.first_coll_aabb_index);
                pending.extend(first..first + usize::from(leaf.coll_aabb_count));
            }
            let mut seen = vec![false; mesh.aabb_trees.len()];
            while let Some(index) = pending.pop() {
                if std::mem::replace(&mut seen[index], true) {
                    continue;
                }
                let node = &mesh.aabb_trees[index];
                if node.child_count == 0 {
                    cover(&mesh.partitions[node.u as usize]);
                } else {
                    let first = node.u as usize;
                    pending.extend(first..first + usize::from(node.child_count));
                }
            }
        }
        if covered
            .iter()
            .enumerate()
            .any(|(tri, covered)| !covered && mesh.tri_content_flags[tri] != 0)
        {
            return Err(ClipCollisionError::InvalidSemantics(
                "triangle query coverage",
            ));
        }
        Ok(())
    }

    fn map_ref(&self) -> clipmap_iw4::ClipMapRef<'_, ClipBrush> {
        clipmap_iw4::ClipMapRef {
            nodes: &self.nodes,
            leaves: &self.leaves,
            leafbrushes: &self.leafbrushes,
            brushes: &self.brushes,
        }
    }

    pub fn box_sight_clear(&self, start: [f32; 3], end: [f32; 3], mask: u32) -> bool {
        let map = self.map_ref();
        let ext = clipmap_iw4::TraceExtents::new(start, end, [0.0; 3], [0.0; 3], mask);
        let mesh = self.mesh.as_ref().as_ref();
        let trace = clipmap_iw4::trace_brush_and_mesh(&map, &mesh, &ext, &|_piece| true);
        trace.startsolid == 0 && trace.fraction >= 1.0
    }

    pub fn sweep_box(
        &self,
        start: [f32; 3],
        end: [f32; 3],
        mins: [f32; 3],
        maxs: [f32; 3],
        mask: u32,
    ) -> ClipSweepHit {
        let map = self.map_ref();
        let ext = clipmap_iw4::TraceExtents::new(start, end, mins, maxs, mask);
        let mesh = self.mesh.as_ref().as_ref();
        let trace = clipmap_iw4::trace_brush_and_mesh(&map, &mesh, &ext, &|_piece| true);
        ClipSweepHit {
            coverage: self.coverage,
            fraction: trace.fraction,
            normal: trace.normal,
            endpos: trace.endpos,
            startsolid: trace.startsolid != 0,
            allsolid: trace.allsolid != 0,
            surface_flags: trace.surface_flags,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ClipSweepHit {
    pub coverage: CollisionCoverage,
    pub fraction: f32,
    pub normal: [f32; 3],
    pub endpos: [f32; 3],
    pub startsolid: bool,
    pub allsolid: bool,

    pub surface_flags: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipCollisionError {
    MissingTables,
    StaticModel { index: usize, reason: &'static str },
    Truncated,

    LeafbrushIndexOverflow,
    InvalidSemantics(&'static str),
}

impl core::fmt::Display for ClipCollisionError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::StaticModel { index, reason } => write!(f, "clip static model {index}: {reason}"),
            Self::InvalidSemantics(reason) => {
                write!(f, "collision semantics or references are invalid: {reason}")
            }
            Self::MissingTables => write!(f, "clipmap brush tables were not retained"),
            Self::Truncated => write!(f, "clipmap brush bytes truncated in arena"),
            Self::LeafbrushIndexOverflow => {
                write!(
                    f,
                    "leafbrush table length does not fit first_brush/num_brushes index types"
                )
            }
        }
    }
}

pub fn leafbrush_range(
    first_len: usize,
    after_len: usize,
) -> Result<(u32, u16), ClipCollisionError> {
    let first = u32::try_from(first_len).map_err(|_| ClipCollisionError::LeafbrushIndexOverflow)?;
    let count = after_len
        .checked_sub(first_len)
        .ok_or(ClipCollisionError::LeafbrushIndexOverflow)?;
    let num = u16::try_from(count).map_err(|_| ClipCollisionError::LeafbrushIndexOverflow)?;
    Ok((first, num))
}

pub fn gate_leafbrush_index_fits(leafbrush_count: usize) -> Result<(), ClipCollisionError> {
    if leafbrush_count > u32::MAX as usize {
        return Err(ClipCollisionError::LeafbrushIndexOverflow);
    }
    Ok(())
}

pub fn build_clip_collision(
    s: &ZoneStream<'_>,
    g: ClipMapGeometry,
) -> Result<ClipCollision, ClipCollisionError> {
    let brushes_ptr = g.brushes.ok_or(ClipCollisionError::MissingTables)?;
    let bounds_ptr = g.brush_bounds.ok_or(ClipCollisionError::MissingTables)?;
    let contents_ptr = g.brush_contents.ok_or(ClipCollisionError::MissingTables)?;
    let sides_base = g.brush_sides;
    let materials = g.materials;

    let mut out = ClipCollision {
        brushes: Vec::with_capacity(g.brush_count),
        ..ClipCollision::default()
    };

    for i in 0..g.brush_count {
        let brush = brushes_ptr.at(i * s.layout(sz::CBRUSH, 48));
        let bound = bounds_ptr.at(i * 24);
        let contents = s
            .u32_at(contents_ptr, i * 4)
            .map_err(|_| ClipCollisionError::Truncated)?;

        let mid = [
            s.f32_at(bound, 0)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 4)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 8)
                .map_err(|_| ClipCollisionError::Truncated)?,
        ];
        let half = [
            s.f32_at(bound, 12)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 16)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 20)
                .map_err(|_| ClipCollisionError::Truncated)?,
        ];
        let mins = [mid[0] - half[0], mid[1] - half[1], mid[2] - half[2]];
        let maxs = [mid[0] + half[0], mid[1] + half[1], mid[2] + half[2]];

        let mut planes = Vec::with_capacity(6);
        planes.push([1.0, 0.0, 0.0, maxs[0]]);
        planes.push([-1.0, 0.0, 0.0, -mins[0]]);
        planes.push([0.0, 1.0, 0.0, maxs[1]]);
        planes.push([0.0, -1.0, 0.0, -mins[1]]);
        planes.push([0.0, 0.0, 1.0, maxs[2]]);
        planes.push([0.0, 0.0, -1.0, -mins[2]]);

        let mut axial_mat = [0u16; 6];
        for (i, axial_mat_entry) in axial_mat[..6].iter_mut().enumerate() {
            (*axial_mat_entry) = s
                .u16_at(brush, s.layout(12, 24) + i * 2)
                .map_err(|_| ClipCollisionError::Truncated)?;
        }
        let mut plane_surface_flags = Vec::with_capacity(6);
        plane_surface_flags.extend_from_slice(&axial_plane_flags(axial_mat, |idx| {
            material_flags(s, materials, idx)
        }));

        let numsides = s
            .u16_at(brush, 0)
            .map_err(|_| ClipCollisionError::Truncated)? as usize;
        let glass_encoded = s
            .u16_at(brush, 2)
            .map_err(|_| ClipCollisionError::Truncated)?;
        if let (Some(sides_all), Some(first)) = (sides_base, side_first(s, brush, sides_base)?) {
            for j in 0..numsides {
                let side = sides_all.at((first + j) * s.layout(sz::CBRUSH_SIDE, 16));
                if let Some(plane) = read_side_plane(s, side)? {
                    planes.push(plane);
                    let mat = s
                        .u16_at(side, s.layout(4, 8))
                        .map_err(|_| ClipCollisionError::Truncated)?
                        as usize;
                    plane_surface_flags.push(material_flags(s, materials, mat));
                }
            }
        }

        debug_assert_eq!(planes.len(), plane_surface_flags.len());
        out.brushes.push(ClipBrush {
            planes,
            contents,
            plane_surface_flags,
            glass_encoded,
        });
    }

    extract_bsp_tables(s, g, &mut out)?;
    extract_mesh_tables(s, g, &mut out)?;
    extract_cmodels(s, g, &mut out)?;
    gate_leafbrush_index_fits(out.leafbrushes.len())?;

    out.validate(asset_core::FamilyId::IW4)?;
    Ok(out)
}

pub fn attach_static_models(
    s: &ZoneStream<'_>,
    g: ClipMapGeometry,
    catalog: &XModelCollCatalog,
    out: &mut ClipCollision,
) {
    extract_static_models(s, g, catalog, out);
    if out.static_models.len() != g.static_model_count {
        out.coverage = CollisionCoverage::Unvalidated;
    }
}

fn extract_mesh_tables(
    s: &ZoneStream<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    with_iw4_collision_reader(s, |reader| native_extract_mesh_tables(reader, g, out))
}

fn extract_cmodels(
    s: &ZoneStream<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    with_iw4_collision_reader(s, |reader| native_extract_cmodels(reader, g, out))
}

fn extract_static_models(
    s: &ZoneStream<'_>,
    g: ClipMapGeometry,
    catalog: &XModelCollCatalog,
    out: &mut ClipCollision,
) {
    with_iw4_collision_reader(s, |reader| {
        native_extract_static_models(reader, g, catalog, out)
    })
}

fn read_xmodel_coll_surfs(
    s: &ZoneStream<'_>,
    arr: Ptr,
    num: usize,
) -> Vec<clipmap_iw4::XModelCollSurf> {
    with_iw4_collision_reader(s, |reader| native_read_xmodel_coll_surfs(reader, arr, num))
}

fn extract_bsp_tables(
    s: &ZoneStream<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    with_iw4_collision_reader(s, |reader| native_extract_bsp_tables(reader, g, out))
}

pub const LEAFBRUSH_NODE_MAX_DEPTH: usize = 64;

pub fn leafbrush_node_visits(index: usize, count: i16, off0: usize, off1: usize) -> Vec<usize> {
    let mut visits = Vec::with_capacity(3);
    if count < 0 {
        visits.push(index + 1);
    }

    if off0 != 0 {
        visits.push(index + off0);
    }
    if off1 != 0 {
        visits.push(index + off1);
    }
    visits
}

fn side_first(
    s: &ZoneStream<'_>,
    brush: Ptr,
    sides_all: Option<Ptr>,
) -> Result<Option<usize>, ClipCollisionError> {
    let Some(sides_all) = sides_all else {
        return Ok(None);
    };
    match s
        .ptr_at(brush, s.layout(4, 8))
        .map_err(|_| ClipCollisionError::Truncated)?
    {
        ZonePtr::Offset(p) if p.block == sides_all.block && p.offset >= sides_all.offset => Ok(
            Some((p.offset - sides_all.offset) as usize / s.layout(sz::CBRUSH_SIDE, 16)),
        ),
        _ => Ok(None),
    }
}

fn read_side_plane(s: &ZoneStream<'_>, side: Ptr) -> Result<Option<[f32; 4]>, ClipCollisionError> {
    with_iw4_collision_reader(s, |reader| native_read_side_plane(reader, side))
}

fn material_flags(s: &ZoneStream<'_>, materials: Option<Ptr>, index: usize) -> u32 {
    let Some(base) = materials else {
        return 0;
    };
    s.u32_at(
        base.at(index * s.layout(sz::CLIP_MATERIAL, 16)),
        s.layout(4, 8),
    )
    .unwrap_or(0)
}

pub fn axial_plane_flags(axial_mat: [u16; 6], flag_of: impl Fn(usize) -> u32) -> [u32; 6] {
    [
        flag_of(axial_mat[3] as usize),
        flag_of(axial_mat[0] as usize),
        flag_of(axial_mat[4] as usize),
        flag_of(axial_mat[1] as usize),
        flag_of(axial_mat[5] as usize),
        flag_of(axial_mat[2] as usize),
    ]
}

/// Adapter for collision tables shared by the native zone formats.
pub struct NativeCollisionReader<'a> {
    pub slice: &'a dyn Fn(Ptr, usize, usize) -> Option<&'a [u8]>,
    pub pointer: &'a dyn Fn(Ptr, usize) -> Result<ZonePtr, ClipCollisionError>,
    pub alias: &'a dyn Fn(Ptr) -> Ptr,
    pub string: &'a dyn Fn(Ptr) -> Option<&'a str>,
    pub wide: bool,
    pub family: NativeCollisionFamily,
    pub remap_flags: fn(u32) -> u32,
}

impl NativeCollisionReader<'_> {
    fn t5(&self) -> bool {
        self.family == NativeCollisionFamily::T5
    }
    fn t6(&self) -> bool {
        self.family == NativeCollisionFamily::T6
    }
    fn treyarch(&self) -> bool {
        matches!(
            self.family,
            NativeCollisionFamily::T5 | NativeCollisionFamily::T6
        )
    }
    fn iw5(&self) -> bool {
        self.family == NativeCollisionFamily::Iw5
    }
    fn layout(&self, narrow: usize, wide: usize) -> usize {
        if self.wide { wide } else { narrow }
    }
    fn bytes<const N: usize>(&self, p: Ptr, off: usize) -> Result<[u8; N], ClipCollisionError> {
        (self.slice)(p, off, N)
            .and_then(|b| b.try_into().ok())
            .ok_or(ClipCollisionError::Truncated)
    }
    fn u8_at(&self, p: Ptr, off: usize) -> Result<u8, ClipCollisionError> {
        Ok(self.bytes::<1>(p, off)?[0])
    }
    fn u16_at(&self, p: Ptr, off: usize) -> Result<u16, ClipCollisionError> {
        Ok(u16::from_le_bytes(self.bytes(p, off)?))
    }
    fn i16_at(&self, p: Ptr, off: usize) -> Result<i16, ClipCollisionError> {
        Ok(i16::from_le_bytes(self.bytes(p, off)?))
    }
    fn u32_at(&self, p: Ptr, off: usize) -> Result<u32, ClipCollisionError> {
        Ok(u32::from_le_bytes(self.bytes(p, off)?))
    }
    fn i32_at(&self, p: Ptr, off: usize) -> Result<i32, ClipCollisionError> {
        Ok(i32::from_le_bytes(self.bytes(p, off)?))
    }
    fn f32_at(&self, p: Ptr, off: usize) -> Result<f32, ClipCollisionError> {
        Ok(f32::from_le_bytes(self.bytes(p, off)?))
    }
    fn ptr_at(&self, p: Ptr, off: usize) -> Result<ZonePtr, ClipCollisionError> {
        (self.pointer)(p, off)
    }
    fn resolve_alias(&self, p: Ptr) -> Ptr {
        (self.alias)(p)
    }
    fn cstr(&self, p: Ptr) -> Option<&str> {
        (self.string)(p)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NativeCollisionFamily {
    Iw4,
    Iw5,
    T5,
    T6,
}

pub fn native_extract_mesh_tables(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    let mesh = std::sync::Arc::make_mut(&mut out.mesh);
    if (g.vert_count != 0 && g.verts.is_none())
        || (g.tri_count != 0 && g.tri_indices.is_none())
        || (g.material_count != 0 && g.materials.is_none())
    {
        return Err(ClipCollisionError::MissingTables);
    }
    let Some(verts_ptr) = g.verts else {
        return Ok(());
    };
    mesh.verts.reserve(g.vert_count);
    for i in 0..g.vert_count {
        let v = verts_ptr.at(i * 12);
        mesh.verts
            .push([s.f32_at(v, 0)?, s.f32_at(v, 4)?, s.f32_at(v, 8)?]);
    }
    if let Some(idx_ptr) = g.tri_indices {
        let n = g.tri_count.saturating_mul(3);
        mesh.tri_indices.reserve(n);
        for i in 0..n {
            let id = s.u16_at(idx_ptr, i * 2)?;
            mesh.tri_indices.push(id);
        }
    }
    if let Some(walk_ptr) = g.tri_edge_is_walkable {
        let n = g.tri_count.saturating_mul(3).div_ceil(32) * 4;
        if s.t6() {
            let bits = (s.slice)(walk_ptr, 0, n).ok_or(ClipCollisionError::Truncated)?;
            mesh.tri_edge_is_walkable.reserve(g.tri_count);
            for i in 0..g.tri_count {
                let mut value = 0;
                for e in 0..3 {
                    let bit = i * 3 + e;
                    value |= ((bits[bit / 8] >> (bit % 8)) & 1) << e;
                }
                mesh.tri_edge_is_walkable.push(value);
            }
        } else {
            mesh.tri_edge_is_walkable.reserve(n);
            for i in 0..n {
                let b = s.u8_at(walk_ptr, i)?;
                mesh.tri_edge_is_walkable.push(b);
            }
        }
    }
    out.materials = native_extract_clip_materials(s, g)?;
    native_extract_aabb_forest(s, g, out)?;
    native_assign_mesh_materials(s, g, out);
    Ok(())
}

fn native_extract_aabb_forest(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    let mesh = std::sync::Arc::make_mut(&mut out.mesh);
    if let Some(parts) = g.collision_partitions {
        mesh.partitions.reserve(g.partition_count);
        for i in 0..g.partition_count {
            let p = parts.at(i * if s.t5() {
                20
            } else if s.t6() {
                16
            } else {
                s.layout(sz::COLLISION_PARTITION, 16)
            });
            let tri_n = s.u8_at(p, 0)?;
            let seg = if s.treyarch() { 0 } else { s.u8_at(p, 2)? };
            let first = s.i32_at(p, 4)?;
            let border_n = if s.treyarch() { 0 } else { s.u8_at(p, 1)? };
            let first_border = mesh.borders.len() as u32;
            if border_n != 0
                && let ZonePtr::Offset(b) = s.ptr_at(p, 8)?
            {
                let b = s.resolve_alias(b);
                for k in 0..border_n as usize {
                    let f = |o: usize| s.f32_at(b, k * 28 + o);
                    mesh.borders.push(clipmap_iw4::ClipBorder {
                        dist_eq: [f(0)?, f(4)?, f(8)?],
                        z_base: f(12)?,
                        z_slope: f(16)?,
                        start: f(20)?,
                        length: f(24)?,
                    });
                }
            }
            let border_count = (mesh.borders.len() as u32 - first_border) as u8;
            mesh.partitions.push(clipmap_iw4::ClipPartition {
                tri_count: tri_n,
                first_tri: first,
                first_vert_segment: seg,
                border_count,
                first_border,
            });
        }
    }
    if let Some(trees) = g.collision_aabb_trees {
        mesh.aabb_trees.reserve(g.aabb_tree_count);
        for i in 0..g.aabb_tree_count {
            let node = trees.at(i * sz::COLLISION_AABB_TREE);
            let origin = [s.f32_at(node, 0)?, s.f32_at(node, 4)?, s.f32_at(node, 8)?];
            let material_index = s.u16_at(node, 12)?;
            let child_count = s.u16_at(node, 14)?;
            let half_size = [
                s.f32_at(node, 16)?,
                s.f32_at(node, 20)?,
                s.f32_at(node, 24)?,
            ];
            let u = s.i32_at(node, 28)?;
            mesh.aabb_trees.push(clipmap_iw4::ClipAabbNode {
                origin,
                half_size,
                material_index,
                child_count,
                u,
            });
        }
    }
    if !s.treyarch() {
        mesh.aabb_roots = clipmap_iw4::aabb_forest_roots(&mesh.aabb_trees).into();
    }
    Ok(())
}

fn native_assign_mesh_materials(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) {
    if g.tri_count == 0 && !s.treyarch() {
        return;
    }
    let mesh = Arc::make_mut(&mut out.mesh);
    let leaves: Vec<_> = mesh
        .aabb_trees
        .iter()
        .filter(|n| n.child_count == 0)
        .map(|n| (n.material_index, n.u))
        .collect();
    let mut partitions: Vec<_> = mesh
        .partitions
        .iter()
        .map(|p| (p.tri_count, p.first_tri))
        .collect();
    // IW4/IW5 historically retain empty slots for missing partition tables.
    if !s.treyarch() {
        partitions.resize(g.partition_count, (0, 0));
    }
    let material_sflags: Vec<_> = out.materials.iter().map(|m| m.surface_flags).collect();
    let material_cflags: Vec<_> = out.materials.iter().map(|m| m.content_flags).collect();
    mesh.tri_surface_flags =
        clipmap_iw4::flatten_tri_surface_flags(&leaves, &partitions, &material_sflags, g.tri_count)
            .into();
    mesh.tri_content_flags =
        clipmap_iw4::flatten_tri_surface_flags(&leaves, &partitions, &material_cflags, g.tri_count)
            .into();
    out.tri_material_index =
        clipmap_iw4::flatten_tri_material_index(&leaves, &partitions, g.tri_count);
}

fn native_extract_clip_materials(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
) -> Result<Vec<ClipMapMaterial>, ClipCollisionError> {
    let mut out = Vec::with_capacity(g.material_count);
    let Some(mats) = g.materials else {
        if g.material_count != 0 {
            return Err(ClipCollisionError::MissingTables);
        }
        return Ok(out);
    };
    for i in 0..g.material_count {
        if s.t5() {
            let slot = mats.at(i * 72);
            let bytes = (s.slice)(slot, 0, 64).ok_or(ClipCollisionError::Truncated)?;
            let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
            let flags = s.u32_at(slot, 64)?;
            out.push(ClipMapMaterial {
                name: String::from_utf8_lossy(&bytes[..end]).into_owned(),
                source_surface_flags: flags,
                surface_flags: (s.remap_flags)(flags),
                content_flags: s.u32_at(slot, 68)?,
            });
            continue;
        }
        let slot = mats.at(i * s.layout(sz::CLIP_MATERIAL, 16));
        let name = match s.ptr_at(slot, 0)? {
            ZonePtr::Offset(p) => s.cstr(s.resolve_alias(p)).unwrap_or("").to_owned(),
            _ => String::new(),
        };
        let surface_flags = s.u32_at(slot, s.layout(4, 8))?;
        let content_flags = s.u32_at(slot, s.layout(8, 12))?;
        out.push(ClipMapMaterial {
            name,
            source_surface_flags: surface_flags,
            surface_flags: (s.remap_flags)(surface_flags),
            content_flags,
        });
    }
    Ok(out)
}

pub fn native_extract_cmodels(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    let Some(cmodels_ptr) = g.cmodels else {
        return Ok(());
    };
    let lb_nodes = g.leafbrush_nodes;
    out.cmodels.reserve(g.cmodel_count);
    for i in 0..g.cmodel_count {
        let cm = cmodels_ptr.at(i * if s.iw5() {
            s.layout(72, 80)
        } else if s.t6() {
            76
        } else if s.t5() {
            72
        } else {
            sz::CMODEL
        });
        let midpoint = [s.f32_at(cm, 0)?, s.f32_at(cm, 4)?, s.f32_at(cm, 8)?];
        let half_size = [s.f32_at(cm, 12)?, s.f32_at(cm, 16)?, s.f32_at(cm, 20)?];
        let radius = s.f32_at(cm, 24)?;

        if !s.treyarch()
            && !s.iw5()
            && half_size
                .iter()
                .any(|value| !value.is_finite() || *value < 0.0)
        {
            return Err(ClipCollisionError::InvalidSemantics(
                "collision model half-size",
            ));
        }
        let (mins, maxs) = if s.treyarch() {
            (midpoint, half_size)
        } else {
            (
                std::array::from_fn(|axis| midpoint[axis] - half_size[axis]),
                std::array::from_fn(|axis| midpoint[axis] + half_size[axis]),
            )
        };

        let lb_index = s.i32_at(
            cm,
            if s.iw5() {
                s.layout(68, 76)
            } else if s.t6() {
                68
            } else {
                64
            },
        )?;
        let first_len = out.leafbrushes.len();
        if lb_index >= if s.treyarch() { 1 } else { 0 }
            && let Some(lb_base) = lb_nodes
        {
            let result =
                native_append_leafbrush_node(s, lb_base, lb_index as usize, &mut out.leafbrushes);
            // IW5 tolerates an unreadable embedded cmodel leafbrush tree.
            if s.iw5() && result.is_err() {
                out.leafbrushes.truncate(first_len);
            } else {
                result?;
            }
        }
        let (first, num) = leafbrush_range(first_len, out.leafbrushes.len())?;
        out.cmodels.push(ClipCmodel {
            mins,
            maxs,
            radius,
            first_brush: first,
            num_brushes: num,
        });
    }
    Ok(())
}

pub fn native_extract_static_models(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
    catalog: &XModelCollCatalog,
    out: &mut ClipCollision,
) {
    let Some(arr) = g.static_models else {
        return;
    };
    out.static_models.reserve(g.static_model_count);
    for i in 0..g.static_model_count {
        let sm = arr.at(i * s.layout(sz::C_STATIC_MODEL, 80));
        if let Some(placed) = native_read_placed_static_model(s, sm, i as u32, catalog) {
            out.static_models.push(placed);
        }
    }
}

fn native_read_placed_static_model(
    s: &NativeCollisionReader<'_>,
    sm: Ptr,
    index: u32,
    catalog: &XModelCollCatalog,
) -> Option<ClipPlacedStaticModel> {
    let body = match s.ptr_at(sm, 0).ok()? {
        ZonePtr::Offset(p) => {
            if s.iw5() {
                s.resolve_alias(p)
            } else {
                p
            }
        }
        ZonePtr::Following | ZonePtr::Insert if !s.iw5() => sm,
        _ => return None,
    };
    let captured = catalog.get(body)?;
    let origin = [
        s.f32_at(sm, s.layout(4, 8)).ok()?,
        s.f32_at(sm, s.layout(8, 12)).ok()?,
        s.f32_at(sm, s.layout(12, 16)).ok()?,
    ];
    let mut inv_scaled_axis = [[0.0_f32; 3]; 3];
    #[expect(
        clippy::needless_range_loop,
        reason = "Matrix elimination uses coupled row and column indices."
    )]
    for row in 0..3 {
        #[expect(
            clippy::needless_range_loop,
            reason = "Matrix elimination uses coupled row and column indices."
        )]
        for col in 0..3 {
            inv_scaled_axis[row][col] = s
                .f32_at(sm, s.layout(0x10, 20) + (row * 3 + col) * 4)
                .ok()?;
        }
    }
    let bounds_mid = [
        s.f32_at(sm, s.layout(0x34, 56)).ok()?,
        s.f32_at(sm, s.layout(0x38, 60)).ok()?,
        s.f32_at(sm, s.layout(0x3c, 64)).ok()?,
    ];
    let bounds_half = [
        s.f32_at(sm, s.layout(0x40, 68)).ok()?,
        s.f32_at(sm, s.layout(0x44, 72)).ok()?,
        s.f32_at(sm, s.layout(0x48, 76)).ok()?,
    ];
    if !origin.iter().all(|v| v.is_finite())
        || !bounds_mid.iter().all(|v| v.is_finite())
        || !bounds_half.iter().all(|v| v.is_finite() && *v >= 0.0)
    {
        return None;
    }
    Some(ClipPlacedStaticModel {
        index,
        name: captured.name.clone(),
        model: clipmap_iw4::ClipStaticModel {
            origin,
            inv_scaled_axis,
            bounds_mid,
            bounds_half,
            coll: captured.coll.clone(),
        },
    })
}

pub fn native_read_xmodel_coll_surfs(
    s: &NativeCollisionReader<'_>,
    arr: Ptr,
    num: usize,
) -> Vec<clipmap_iw4::XModelCollSurf> {
    (0..num)
        .filter_map(|i| {
            let row = arr.at(i * s.layout(sz::XMODEL_COLL_SURF, 48));
            let midpoint = [
                s.f32_at(row, s.layout(8, 12)).ok()?,
                s.f32_at(row, s.layout(12, 16)).ok()?,
                s.f32_at(row, s.layout(16, 20)).ok()?,
            ];
            let half_size = [
                s.f32_at(row, s.layout(20, 24)).ok()?,
                s.f32_at(row, s.layout(24, 28)).ok()?,
                s.f32_at(row, s.layout(28, 32)).ok()?,
            ];
            let bone_idx = s.i32_at(row, s.layout(32, 36)).ok()?;
            let contents = s.u32_at(row, s.layout(36, 40)).ok()?;
            let surf_flags = s.u32_at(row, s.layout(40, 44)).ok()?;
            let num_tris = s.i32_at(row, s.layout(4, 8)).ok()?.max(0) as usize;
            if num_tris > 1_000_000 {
                return None;
            }
            let tris = match s.ptr_at(row, 0).ok()? {
                ZonePtr::Offset(p) => native_read_xmodel_coll_tris(s, s.resolve_alias(p), num_tris),
                _ => Vec::new(),
            };
            Some(clipmap_iw4::XModelCollSurf {
                tris,
                midpoint,
                half_size,
                bone_idx,
                contents,
                surf_flags,
            })
        })
        .collect()
}

fn native_read_xmodel_coll_tris(
    s: &NativeCollisionReader<'_>,
    arr: Ptr,
    num: usize,
) -> Vec<clipmap_iw4::XModelCollTri> {
    (0..num)
        .filter_map(|i| {
            let t = arr.at(i * sz::XMODEL_COLL_TRI);
            let f = |off: usize| s.f32_at(t, off).ok();
            Some(clipmap_iw4::XModelCollTri {
                plane: [f(0)?, f(4)?, f(8)?, f(12)?],
                svec: [f(16)?, f(20)?, f(24)?, f(28)?],
                tvec: [f(32)?, f(36)?, f(40)?, f(44)?],
            })
        })
        .collect()
}

pub fn native_extract_bsp_tables(
    s: &NativeCollisionReader<'_>,
    g: ClipMapGeometry,
    out: &mut ClipCollision,
) -> Result<(), ClipCollisionError> {
    let Some(nodes_ptr) = g.nodes else {
        return if s.t5() || (s.t6() && g.node_count > 0) {
            Err(ClipCollisionError::MissingTables)
        } else {
            Ok(())
        };
    };
    let Some(leaves_ptr) = g.leaves else {
        return if s.t5() || (s.t6() && g.leaf_count > 0) {
            Err(ClipCollisionError::MissingTables)
        } else {
            Ok(())
        };
    };
    if s.t5() && g.leafbrush_nodes.is_none() {
        return Err(ClipCollisionError::MissingTables);
    }
    if !s.treyarch() && g.leafbrushes.is_none() {
        return Ok(());
    }

    out.nodes.reserve(g.node_count);
    for i in 0..g.node_count {
        let node = nodes_ptr.at(i * s.layout(sz::C_NODE, 16));
        let plane = match s.ptr_at(node, 0)? {
            ZonePtr::Offset(p) => [
                s.f32_at(p, 0)?,
                s.f32_at(p, 4)?,
                s.f32_at(p, 8)?,
                s.f32_at(p, 12)?,
            ],
            _ if s.treyarch() => return Err(ClipCollisionError::MissingTables),
            _ => [0.0, 0.0, 1.0, 0.0],
        };
        let c0 = s.i16_at(node, s.layout(4, 8))? as i32;
        let c1 = s.i16_at(node, s.layout(6, 10))? as i32;
        out.nodes.push(ClipBspNode {
            plane,
            children: [c0, c1],
        });
    }

    let lb_nodes = g.leafbrush_nodes;
    out.leaves.reserve(g.leaf_count);
    for i in 0..g.leaf_count {
        let leaf = leaves_ptr.at(i * if s.treyarch() { 44 } else { sz::C_LEAF });
        let lb_index = s.i32_at(leaf, 36)?;
        let first_len = out.leafbrushes.len();
        if lb_index >= if s.treyarch() { 1 } else { 0 } {
            if let Some(lb_base) = lb_nodes {
                native_append_leafbrush_node(s, lb_base, lb_index as usize, &mut out.leafbrushes)?;
            } else if s.treyarch() {
                return Err(ClipCollisionError::MissingTables);
            }
        }
        let (first, num) = leafbrush_range(first_len, out.leafbrushes.len())?;
        let first_coll_aabb_index = s.u16_at(leaf, 0)?;
        let coll_aabb_count = s.u16_at(leaf, 2)?;
        out.leaves.push(ClipBspLeaf {
            first_brush: first,
            num_brushes: num,
            first_coll_aabb_index,
            coll_aabb_count,
        });
    }

    if s.treyarch() {
        let mut roots = std::collections::BTreeSet::new();
        for leaf in &out.leaves {
            for id in u32::from(leaf.first_coll_aabb_index)
                ..u32::from(leaf.first_coll_aabb_index) + u32::from(leaf.coll_aabb_count)
            {
                roots.insert(u16::try_from(id).map_err(|_| ClipCollisionError::Truncated)?);
            }
        }
        Arc::make_mut(&mut out.mesh).aabb_roots = roots.into_iter().collect();
    } else if out.leafbrushes.is_empty()
        && g.leafbrush_count > 0
        && let Some(leafbrushes_ptr) = g.leafbrushes
    {
        for i in 0..g.leafbrush_count {
            let id = s.u16_at(leafbrushes_ptr, i * 2)?;
            out.leafbrushes.push(id);
        }
    }

    Ok(())
}

fn native_append_leafbrush_node(
    s: &NativeCollisionReader<'_>,
    lb_base: Ptr,
    index: usize,
    out: &mut Vec<u16>,
) -> Result<(), ClipCollisionError> {
    native_append_leafbrush_node_at(s, lb_base, index, 0, out)
}

fn native_append_leafbrush_node_at(
    s: &NativeCollisionReader<'_>,
    lb_base: Ptr,
    index: usize,
    depth: usize,
    out: &mut Vec<u16>,
) -> Result<(), ClipCollisionError> {
    if depth > LEAFBRUSH_NODE_MAX_DEPTH {
        return if s.treyarch() {
            Err(ClipCollisionError::Truncated)
        } else {
            Ok(())
        };
    }
    let node = lb_base.at(index * s.layout(sz::C_LEAF_BRUSH_NODE, 24));
    let count = s.i16_at(node, 2)?;
    if count > 0 {
        if let ZonePtr::Offset(brushes) = s.ptr_at(node, 8)? {
            for j in 0..count as usize {
                out.push(s.u16_at(brushes, j * 2)?);
            }
        } else if s.treyarch() {
            return Err(ClipCollisionError::MissingTables);
        }
        return Ok(());
    }

    let off0 = s.u16_at(node, 16)? as usize;
    let off1 = s.u16_at(node, 18)? as usize;
    let mut visits = leafbrush_node_visits(index, count, off0, off1);
    // T5 used a LIFO worklist; retain its sibling traversal order.
    if s.t5() {
        visits.reverse();
    }
    for next in visits {
        native_append_leafbrush_node_at(s, lb_base, next, depth + 1, out)?;
    }
    Ok(())
}

pub fn native_read_side_plane(
    s: &NativeCollisionReader<'_>,
    side: Ptr,
) -> Result<Option<[f32; 4]>, ClipCollisionError> {
    match s.ptr_at(side, 0)? {
        ZonePtr::Offset(plane) => Ok(Some([
            s.f32_at(plane, 0)?,
            s.f32_at(plane, 4)?,
            s.f32_at(plane, 8)?,
            s.f32_at(plane, 12)?,
        ])),
        _ => Ok(None),
    }
}

fn with_iw4_collision_reader<T>(
    s: &ZoneStream<'_>,
    f: impl FnOnce(&NativeCollisionReader<'_>) -> T,
) -> T {
    f(&NativeCollisionReader {
        slice: &|p, off, len| s.slice_at(p, off, len).ok(),
        pointer: &|p, off| s.ptr_at(p, off).map_err(|_| ClipCollisionError::Truncated),
        alias: &|p| s.resolve_alias(p),
        string: &|p| s.cstr(p).ok(),
        wide: s.layout(4, 8) == 8,
        family: NativeCollisionFamily::Iw4,
        remap_flags: |flags| flags,
    })
}
