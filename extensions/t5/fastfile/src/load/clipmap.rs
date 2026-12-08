use super::{AssetLinkSink, always_array, asset_ptr_at, follow_name, runtime_array};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{ClipMapGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream};

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct ClipMapFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::CLIP_MAP);
        plane_count: usize = s.i32_at(p, 8)?.max(0) as usize;
        static_model_count: usize = s.u32_at(p, 0x10)? as usize;
        material_count: usize = s.u32_at(p, 0x18)? as usize;
        brush_side_count: usize = s.u32_at(p, 0x20)? as usize;
        node_count: usize = s.u32_at(p, 0x28)? as usize;
        leaf_count: usize = s.u32_at(p, 0x30)? as usize;
        leafbrush_node_count: usize = s.u32_at(p, 0x38)? as usize;
        leaf_brush_count: usize = s.u32_at(p, 0x40)? as usize;
        leaf_surface_count: usize = s.u32_at(p, 0x48)? as usize;
        vert_count: usize = s.u32_at(p, 0x50)? as usize;
        brush_vert_count: usize = s.u32_at(p, 0x58)? as usize;
        index_count: usize = s.u32_at(p, 0x60)? as usize;
        tri_count: usize = s.i32_at(p, 0x68)?.max(0) as usize;
        border_count: usize = s.i32_at(p, 0x74)?.max(0) as usize;
        partition_count: usize = s.i32_at(p, 0x7c)?.max(0) as usize;
        aabb_tree_count: usize = s.i32_at(p, 0x84)?.max(0) as usize;
        cmodel_count: usize = s.u32_at(p, 0x8c)? as usize;
        brush_count: usize = s.u16_at(p, 0x94)? as usize;
        cluster_count: usize = s.i32_at(p, 0x9c)?.max(0) as usize;
        cluster_bytes: usize = s.i32_at(p, 0xa0)?.max(0) as usize;
        dyn0: usize = s.u16_at(p, 0xfe)? as usize;
        dyn1: usize = s.u16_at(p, 0x100)? as usize;
        dyn2: usize = s.u16_at(p, 0x102)? as usize;
        dyn3: usize = s.u16_at(p, 0x104)? as usize;
        constraint_count: usize = s.i32_at(p, 0x138)?.max(0) as usize;
        rope_count: usize = s.i32_at(p, 0x140)?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_planes(s, p, plane_count)?)] planes: Option<Ptr>;
            #[custom(load_rows(s, p.at(0x14), 4, sz::C_STATIC_MODEL, static_model_count, |s, row| {
                asset_ptr_at(s, links, AssetType::XModel, row.at(sz::C_STATIC_MODEL_XMODEL_OFF))
            })?)] static_models: Option<Ptr>;
            #[custom(always_array(s, p.at(0x1c), 4, sz::DMATERIAL * material_count)?)] materials: Option<Ptr>;
            #[custom(load_rows(s, p.at(0x24), 4, sz::CBRUSH_SIDE, brush_side_count, load_brush_side_plane)?)] _brush_sides: Option<Ptr>;
            #[custom(load_rows(s, p.at(0x2c), 4, sz::C_NODE, node_count, |s, row| {
                if s.begin_body(row)? {
                    let plane = s.alloc_load(4, sz::CPLANE)?;
                    s.fixup_slot(row, plane)?;
                }
                Ok(())
            })?)] nodes: Option<Ptr>;
            #[custom(always_array(s, p.at(0x34), 4, sz::C_LEAF * leaf_count)?)] leaves: Option<Ptr>;
            #[custom(always_array(s, p.at(0x44), 2, 2 * leaf_brush_count)?)] _leaf_brushes: Option<Ptr>;
            #[custom(load_rows(s, p.at(0x3c), 4, sz::C_LEAF_BRUSH_NODE, leafbrush_node_count, load_leaf_brush_node)?)] leafbrush_nodes: Option<Ptr>;
            #[custom(always_array(s, p.at(0x4c), 4, 4 * leaf_surface_count)?)] _leaf_surfaces: Option<Ptr>;
            #[custom(always_array(s, p.at(0x54), 4, 12 * vert_count)?)] verts: Option<Ptr>;
            #[custom(always_array(s, p.at(0x5c), 4, 12 * brush_vert_count)?)] _brush_verts: Option<Ptr>;
            #[custom(always_array(s, p.at(0x64), 2, 2 * index_count)?)] _indices: Option<Ptr>;
            #[custom(always_array(s, p.at(0x6c), 2, 2 * (3 * tri_count))?)] tri_indices: Option<Ptr>;
            #[custom(always_array(s, p.at(0x70), 1, 4 * ((3 * tri_count + 31) >> 5))?)] tri_edge_is_walkable: Option<Ptr>;
            #[custom(always_array(s, p.at(0x78), 4, sz::COLLISION_BORDER * border_count)?)] _borders: Option<Ptr>;
            #[custom(load_rows(s, p.at(0x80), 4, sz::COLLISION_PARTITION, partition_count, |s, row| {
                if s.begin_body(row.at(sz::COLLISION_PARTITION_BORDERS_OFF))? {
                    s.alloc_load(4, sz::COLLISION_BORDER)?;
                }
                Ok(())
            })?)] collision_partitions: Option<Ptr>;
            #[custom(always_array(s, p.at(0x88), 16, sz::COLLISION_AABB_TREE * aabb_tree_count)?)] collision_aabb_trees: Option<Ptr>;
            #[custom(always_array(s, p.at(0x90), 4, sz::C_MODEL * cmodel_count)?)] cmodels: Option<Ptr>;
            #[custom(load_rows(s, p.at(0x98), 16, sz::C_BRUSH, brush_count, load_cbrush)?)] brushes: Option<Ptr>;
            #[custom(always_array(s, p.at(0xa4), 1, cluster_count * cluster_bytes)?)] _clusters: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::MapEnts, p.at(0xac))?)] _map_ents: ();
            #[custom(load_single_cbrush(s, p.at(0xb0))?)] _brush: ();
            #[custom(load_dyn_ent_defs(s, links, p.at(0x108), dyn0)?)] _dyn0_defs: ();
            #[custom(load_dyn_ent_defs(s, links, p.at(0x10c), dyn1)?)] _dyn1_defs: ();
            #[custom(load_dyn_ent_runtime(s, p, dyn0, dyn1, dyn2, dyn3)?)] _dyn_runtime: ();
            #[custom(load_rows(s, p.at(0x13c), 4, sz::PHYS_CONSTRAINT, constraint_count, |s, row| {
                follow_name(s, row, sz::PHYS_CONSTRAINT_BONE1_OFF)?;
                follow_name(s, row, sz::PHYS_CONSTRAINT_BONE2_OFF)?;
                asset_ptr_at(s, links, AssetType::Material, row.at(sz::PHYS_CONSTRAINT_MATERIAL_OFF))
            })?)] _constraints: Option<Ptr>;
            #[custom(runtime_array(s, p.at(0x144), 4, sz::ROPE * rope_count)?)] _ropes: Option<Ptr>;
        }
    }
}

fn load_rows(
    s: &mut ZoneStream<'_>,
    slot: Ptr,
    align: usize,
    row_size: usize,
    count: usize,
    mut load: impl FnMut(&mut ZoneStream<'_>, Ptr) -> Result<()>,
) -> Result<Option<Ptr>> {
    let rows = always_array(s, slot, align, row_size * count)?;
    if let Some(rows) = rows {
        for i in 0..count {
            load(s, rows.at(i * row_size))?;
        }
    }
    Ok(rows)
}

fn load_planes(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    if s.begin_body(p.at(0x0c))? {
        let body = s.alloc_load(4, sz::CPLANE * count)?;
        s.fixup_slot(p.at(0x0c), body)?;
        Ok(Some(body))
    } else if let crate::zone::ZonePtr::Offset(q) = s.ptr_at(p, 0x0c)? {
        Ok(Some(q))
    } else {
        Ok(None)
    }
}

fn load_single_cbrush(s: &mut ZoneStream<'_>, slot: Ptr) -> Result<()> {
    if s.begin_body(slot)? {
        let brush = s.alloc_load(16, sz::C_BRUSH)?;
        s.fixup_slot(slot, brush)?;
        load_cbrush(s, brush)?;
    }
    Ok(())
}

fn load_dyn_ent_runtime(
    s: &mut ZoneStream<'_>,
    p: Ptr,
    dyn0: usize,
    dyn1: usize,
    dyn2: usize,
    dyn3: usize,
) -> Result<()> {
    runtime_array(s, p.at(0x110), 4, sz::DYN_ENTITY_POSE * dyn0)?;
    runtime_array(s, p.at(0x114), 4, sz::DYN_ENTITY_POSE * dyn1)?;
    runtime_array(s, p.at(0x118), 4, sz::DYN_ENTITY_CLIENT * dyn0)?;
    runtime_array(s, p.at(0x11c), 4, sz::DYN_ENTITY_CLIENT * dyn1)?;
    runtime_array(s, p.at(0x120), 4, sz::DYN_ENTITY_SERVER * dyn2)?;
    runtime_array(s, p.at(0x124), 4, sz::DYN_ENTITY_SERVER * dyn3)?;
    runtime_array(s, p.at(0x128), 4, sz::DYN_ENTITY_COLL * dyn0)?;
    runtime_array(s, p.at(0x12c), 4, sz::DYN_ENTITY_COLL * dyn1)?;
    runtime_array(s, p.at(0x130), 4, sz::DYN_ENTITY_COLL * dyn2)?;
    runtime_array(s, p.at(0x134), 4, sz::DYN_ENTITY_COLL * dyn3)?;
    Ok(())
}

pub(super) fn load_clip_map(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    let fields = ClipMapFields::read(s, links)?;
    let name = match s.ptr_at(fields.parent, 0)? {
        crate::zone::ZonePtr::Offset(q) => Some(q),
        _ => None,
    };
    s.record_clip_map(ClipMapGeometry {
        name,
        static_models: fields.static_models,
        static_model_count: fields.static_model_count,
        plane_count: fields.plane_count,
        brush_count: fields.brush_count,
        cmodel_count: fields.cmodel_count,
        leaf_count: fields.leaf_count,
        node_count: fields.node_count,
        vert_count: fields.vert_count,
        tri_count: fields.tri_count,
        planes: fields.planes,
        brushes: fields.brushes,
        verts: fields.verts,
        tri_indices: fields.tri_indices,
        tri_edge_is_walkable: fields.tri_edge_is_walkable,
        materials: fields.materials,
        material_count: fields.material_count,
        collision_partitions: fields.collision_partitions,
        partition_count: fields.partition_count,
        collision_aabb_trees: fields.collision_aabb_trees,
        aabb_tree_count: fields.aabb_tree_count,
        nodes: fields.nodes,
        leaves: fields.leaves,
        leafbrush_nodes: fields.leafbrush_nodes,
        cmodels: fields.cmodels,
    });
    Ok(())
}

fn load_brush_side_plane(s: &mut ZoneStream<'_>, side: Ptr) -> Result<()> {
    if s.begin_body(side.at(sz::CBRUSH_SIDE_PLANE_OFF))? {
        let plane = s.alloc_load(4, sz::CPLANE)?;
        s.fixup_slot(side.at(sz::CBRUSH_SIDE_PLANE_OFF), plane)?;
    }
    Ok(())
}

fn load_leaf_brush_node(s: &mut ZoneStream<'_>, node: Ptr) -> Result<()> {
    let leaf_brush_count = s.i16_at(node, sz::C_LEAF_BRUSH_NODE_COUNT_OFF)?;
    if leaf_brush_count > 0 {
        let count = leaf_brush_count as usize;
        let data = node.at(sz::C_LEAF_BRUSH_NODE_DATA_OFF);
        if s.begin_body(data)? {
            let brushes = s.alloc_load(2, 2 * count)?;
            s.fixup_slot(data, brushes)?;
        }
    }
    Ok(())
}

fn load_cbrush(s: &mut ZoneStream<'_>, brush: Ptr) -> Result<()> {
    if s.begin_body(brush.at(sz::C_BRUSH_SIDES_OFF))? {
        let side = s.alloc_load(4, sz::CBRUSH_SIDE)?;
        s.fixup_slot(brush.at(sz::C_BRUSH_SIDES_OFF), side)?;
        load_brush_side_plane(s, side)?;
    }
    if s.begin_body(brush.at(sz::C_BRUSH_VERTS_OFF))? {
        s.alloc_load(4, 12)?;
    }
    Ok(())
}

fn load_dyn_ent_defs(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<()> {
    let Some(defs) = always_array(s, slot, 4, sz::DYN_ENTITY_DEF * count)? else {
        return Ok(());
    };
    for i in 0..count {
        let d = defs.at(i * sz::DYN_ENTITY_DEF);
        asset_ptr_at(
            s,
            links,
            AssetType::XModel,
            d.at(sz::DYN_ENTITY_DEF_XMODEL_OFF),
        )?;
        asset_ptr_at(
            s,
            links,
            AssetType::XModel,
            d.at(sz::DYN_ENTITY_DEF_DESTROYED_XMODEL_OFF),
        )?;
        asset_ptr_at(
            s,
            links,
            AssetType::Fx,
            d.at(sz::DYN_ENTITY_DEF_DESTROY_FX_OFF),
        )?;
        asset_ptr_at(
            s,
            links,
            AssetType::XModelPieces,
            d.at(sz::DYN_ENTITY_DEF_DESTROY_PIECES_OFF),
        )?;
        asset_ptr_at(
            s,
            links,
            AssetType::PhysPreset,
            d.at(sz::DYN_ENTITY_DEF_PHYS_PRESET_OFF),
        )?;
    }
    Ok(())
}
