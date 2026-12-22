use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    ClipMapGeometry, Ptr, Result, XFILE_BLOCK_RUNTIME, XFILE_BLOCK_TEMP, XFILE_BLOCK_VIRTUAL,
    ZonePtr, ZoneStream,
};

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct ClipMapFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, s.layout(sz::CLIP_MAP, 512));
        info_off: usize = s.layout(8, 16);
        plane_count: usize = s.i32_at(p, info_off)?.max(0) as usize;
        material_count: usize = s.u32_at(p, info_off + s.layout(8, 16))? as usize;
        brush_side_count: usize = s.u32_at(p, info_off + s.layout(16, 32))? as usize;
        leafbrush_node_count: usize = s.u32_at(p, info_off + s.layout(32, 64))? as usize;
        brush_count: usize = s.u16_at(p, info_off + s.layout(48, 96))? as usize;
        static_model_count: usize = s.u32_at(p, s.layout(0x4c, 152))? as usize;
        node_count: usize = s.u32_at(p, s.layout(0x54, 168))? as usize;
        leaf_count: usize = s.u32_at(p, s.layout(0x5c, 184))? as usize;
        vert_count: usize = s.u32_at(p, s.layout(0x64, 200))? as usize;
        tri_count: usize = s.i32_at(p, s.layout(0x6c, 216))?.max(0) as usize;
        cmodel_count: usize = s.u32_at(p, s.layout(0x90, 288))? as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] name: Option<Ptr>;
            #[custom(load_clip_info(s, p.at(info_off))?)] info: ClipInfoFields;
            #[custom(load_clip_info_ptr(s, p.at(s.layout(0x48, 144)))?)] _secondary_info: ();
            #[custom(s.walk_stage = "clip_map.static_models")] _static_models_stage: ();
            #[custom(load_static_models(s, links, p, static_model_count)?)] static_models: Option<Ptr>;
            #[custom(s.walk_stage = "clip_map.nodes")] _nodes_stage: ();
            #[custom(load_nodes(s, p, node_count)?)] nodes: Option<Ptr>;
            #[custom(s.walk_stage = "clip_map.geometry")] _geometry_stage: ();
            #[array((s.layout(0x60, 192), 4, sz::C_LEAF, leaf_count))] leaves: Option<Ptr>;
            #[array((s.layout(0x68, 208), 4, 12, vert_count))] verts: Option<Ptr>;
            #[array((s.layout(0x70, 224), 2, 2, 3 * tri_count))] tri_indices: Option<Ptr>;
            #[bytes((s.layout(0x74, 232), 1, (3 * tri_count).div_ceil(32) * 4))] tri_edge_is_walkable: Option<Ptr>;
            #[custom(s.i32_at(p, s.layout(0x78, 240))?.max(0) as usize)] border_count: usize;
            #[array((s.layout(0x7c, 248), 4, sz::COLLISION_BORDER, border_count))] _borders: Option<Ptr>;
            #[custom(s.i32_at(p, s.layout(0x80, 256))?.max(0) as usize)] partition_count: usize;
            #[custom(load_partitions(s, p, partition_count)?)] collision_partitions: Option<Ptr>;
            #[custom(s.i32_at(p, s.layout(0x88, 272))?.max(0) as usize)] aabb_tree_count: usize;
            #[array((s.layout(0x8c, 280), 16, sz::COLLISION_AABB_TREE, aabb_tree_count))] collision_aabb_trees: Option<Ptr>;
            #[custom(s.walk_stage = "clip_map.cmodels")] _cmodels_stage: ();
            #[custom(load_cmodels(s, p, cmodel_count)?)] cmodels: Option<Ptr>;
            #[custom(s.walk_stage = "clip_map.smodel_nodes")] _smodel_nodes_stage: ();
            #[custom(s.u16_at(p, s.layout(0xbc, 376))? as usize)] smodel_node_count: usize;
            #[array((s.layout(0xc0, 384), 4, sz::SMODEL_AABB_NODE, smodel_node_count))] _smodel_nodes: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::MapEnts, p.at(s.layout(0x98, 304)))?)] _map_ents: ();
            #[custom(s.walk_stage = "clip_map.stages")] _stages_stage: ();
            #[custom(s.u8_at(p, s.layout(0xa0, 320))? as usize)] stage_count: usize;
            #[custom(load_stages(s, p, stage_count)?)] stages: Option<Ptr>;
            #[custom(load_map_triggers(s, p.at(s.layout(0xa4, 328)))?)] stage_trigger: crate::zone::MapEntsGeometry;
            #[custom(s.walk_stage = "clip_map.dyn_entities")] _dyn_entities_stage: ();
            #[custom(load_dyn_entity_defs(s, links, p, 0)?)] _dyn_entity_defs0: ();
            #[custom(load_dyn_entity_defs(s, links, p, 1)?)] _dyn_entity_defs1: ();
            #[custom(load_dyn_entity_runtime(s, p)?)] _dyn_entity_runtime: ();
        }
    }
}

pub(super) fn load_clipmap(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    s.walk_stage = "clip_map";
    let fields = ClipMapFields::read(s, links)?;
    s.record_clip_map(ClipMapGeometry {
        name: fields.name,
        plane_count: fields.plane_count,
        material_count: fields.info.material_count,
        brush_count: fields.brush_count,
        cmodel_count: fields.cmodel_count,
        static_model_count: fields.static_model_count,
        leaf_count: fields.leaf_count,
        node_count: fields.node_count,
        vert_count: fields.vert_count,
        tri_count: fields.tri_count,
        leafbrush_count: fields.info.leafbrush_count,
        partition_count: fields.partition_count,
        aabb_tree_count: fields.aabb_tree_count,
        planes: fields.info.planes,
        materials: fields.info.materials,
        brush_sides: fields.info.brush_sides,
        brushes: fields.info.brushes,
        brush_bounds: fields.info.brush_bounds,
        brush_contents: fields.info.brush_contents,
        nodes: fields.nodes,
        leaves: fields.leaves,
        leafbrushes: fields.info.leafbrushes,
        leafbrush_nodes: fields.info.leafbrush_nodes,
        verts: fields.verts,
        tri_indices: fields.tri_indices,
        tri_edge_is_walkable: fields.tri_edge_is_walkable,
        collision_partitions: fields.collision_partitions,
        collision_aabb_trees: fields.collision_aabb_trees,
        cmodels: fields.cmodels,
        static_models: fields.static_models,
        stages: fields.stages,
        stage_count: if fields.stages.is_some() {
            fields.stage_count
        } else {
            0
        },
        stage_trigger: fields.stage_trigger,
    });
    let _ = (
        fields.material_count,
        fields.brush_side_count,
        fields.leafbrush_node_count,
    );
    Ok(())
}

fn load_static_models(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    count: usize,
) -> Result<Option<Ptr>> {
    let row = s.layout(sz::C_STATIC_MODEL, 80);
    let models = s.plain_array(p, s.layout(0x50, 160), 4, row, count)?;
    if let Some(models) = models {
        for i in 0..count {
            asset_ptr_at(s, links, AssetType::XModel, models.at(i * row))?;
        }
    }
    Ok(models)
}

fn load_nodes(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::C_NODE, 16);
    let nodes = s.plain_array(p, s.layout(0x58, 176), 4, row, count)?;
    if let Some(nodes) = nodes {
        for i in 0..count {
            s.plain_array(nodes.at(i * row), 0, 4, sz::CPLANE, 1)?;
        }
    }
    Ok(nodes)
}

fn load_partitions(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::COLLISION_PARTITION, 16);
    let partitions = s.plain_array(p, s.layout(0x84, 264), 4, row, count)?;
    if let Some(partitions) = partitions {
        for i in 0..count {
            s.plain_array(partitions.at(i * row), 8, 4, sz::COLLISION_BORDER, 1)?;
        }
    }
    Ok(partitions)
}

fn load_cmodels(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::CMODEL, 80);
    let models = s.plain_array(p, s.layout(0x94, 296), 4, row, count)?;
    if let Some(models) = models {
        for i in 0..count {
            load_clip_info_ptr(s, models.at(i * row + s.layout(0x1c, 32)))?;
        }
    }
    Ok(models)
}

fn load_stages(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::STAGE, 24);
    let stages = s.plain_array(p, s.layout(0x9c, 312), 4, row, count)?;
    if let Some(stages) = stages {
        for i in 0..count {
            follow_name(s, stages.at(i * row), 0)?;
        }
    }
    Ok(stages)
}

fn load_dyn_entity_runtime(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    let width = s.pointer_bytes();
    let count_offset = s.layout(0xc4, 392);
    for (base, elem) in [
        (s.layout(0xd0, 416), sz::DYN_ENTITY_POSE),
        (s.layout(0xd8, 432), s.layout(sz::DYN_ENTITY_CLIENT, 24)),
        (s.layout(0xe0, 448), sz::DYN_ENTITY_COLL),
    ] {
        for ty in 0..2 {
            let count = s.u16_at(p, count_offset + ty * 2)? as usize;
            runtime_array(s, p, base + ty * width, 4, elem, count)?;
        }
    }
    Ok(())
}

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct ClipInfoFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        plane_count: usize = s.i32_at(p, 0)?.max(0) as usize;
        material_count: usize = s.u32_at(p, s.layout(8, 16))? as usize;
        brush_side_count: usize = s.u32_at(p, s.layout(0x10, 32))? as usize;
        leafbrush_node_count: usize = s.u32_at(p, s.layout(0x20, 64))? as usize;
        brush_count: usize = s.u16_at(p, s.layout(0x30, 96))? as usize;
        {
            #[custom(s.walk_stage = "clip_info.planes")] _planes_stage: ();
            #[array((s.layout(4, 8), 4, sz::CPLANE, plane_count))] planes: Option<Ptr>;
            #[custom(s.walk_stage = "clip_info.materials")] _materials_stage: ();
            #[custom(load_clip_materials(s, p, material_count)?)] materials: Option<Ptr>;
            #[custom(s.walk_stage = "clip_info.brush_sides")] _brush_sides_stage: ();
            #[custom(load_brush_sides(s, p, brush_side_count)?)] brush_sides: Option<Ptr>;
            #[custom(s.walk_stage = "clip_info.brush_edges")] _brush_edges_stage: ();
            #[custom(s.u32_at(p, s.layout(0x18, 48))? as usize)] brush_edge_count: usize;
            #[bytes((s.layout(0x1c, 56), 1, brush_edge_count))] _brush_edges: Option<Ptr>;
            #[custom(s.walk_stage = "clip_info.leafbrush_nodes")] _leafbrush_nodes_stage: ();
            #[custom(load_leafbrush_nodes(s, p, leafbrush_node_count)?)] leafbrush_nodes: Option<Ptr>;
            #[custom(s.u32_at(p, s.layout(0x28, 80))? as usize)] leafbrush_count: usize;
            #[array((s.layout(0x2c, 88), 2, 2, leafbrush_count))] leafbrushes: Option<Ptr>;
            #[custom(s.walk_stage = "clip_info.brushes")] _brushes_stage: ();
            #[custom(load_brushes(s, p, brush_count)?)] brushes: Option<Ptr>;
            #[array((s.layout(0x38, 112), 128, sz::BOUNDS, brush_count))] brush_bounds: Option<Ptr>;
            #[array((s.layout(0x3c, 120), 4, 4, brush_count))] brush_contents: Option<Ptr>;
        }
    }
}

fn load_clip_info(s: &mut ZoneStream<'_>, p: Ptr) -> Result<ClipInfoFields> {
    ClipInfoFields::read(s, p)
}

fn load_clip_materials(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::CLIP_MATERIAL, 16);
    let materials = s.plain_array(p, s.layout(0xc, 24), 4, row, count)?;
    if let Some(materials) = materials {
        for i in 0..count {
            follow_name(s, materials.at(i * row), 0)?;
        }
    }
    Ok(materials)
}

fn load_brush_sides(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::CBRUSH_SIDE, 16);
    let sides = s.plain_array(p, s.layout(0x14, 40), 4, row, count)?;
    if let Some(sides) = sides {
        for i in 0..count {
            s.plain_array(sides.at(i * row), 0, 4, sz::CPLANE, 1)?;
        }
    }
    Ok(sides)
}

fn load_leafbrush_nodes(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::C_LEAF_BRUSH_NODE, 24);
    let nodes = s.plain_array(p, s.layout(0x24, 72), 4, row, count)?;
    if let Some(nodes) = nodes {
        for i in 0..count {
            let node = nodes.at(i * row);
            let brush_count = s.i16_at(node, 2)?;
            if brush_count > 0 {
                s.plain_array(node, 8, 2, 2, brush_count as usize)?;
            }
        }
    }
    Ok(nodes)
}

fn load_brushes(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::CBRUSH, 48);
    let side = s.layout(sz::CBRUSH_SIDE, 16);
    let brushes = s.plain_array(p, s.layout(0x34, 104), 128, row, count)?;
    if let Some(brushes) = brushes {
        for i in 0..count {
            let brush = brushes.at(i * row);
            s.plain_array(brush, s.layout(4, 8), 4, side, 1)?;
            s.plain_array(brush, s.layout(8, 16), 1, 1, 1)?;
        }
    }
    Ok(brushes)
}

fn load_clip_info_ptr(s: &mut ZoneStream<'_>, slot: Ptr) -> Result<()> {
    s.push(XFILE_BLOCK_TEMP)?;
    match s.ptr_at(slot, 0)? {
        ZonePtr::Null => {}
        ZonePtr::Offset(target) => {
            s.note_offset(target);
        }
        ZonePtr::Following | ZonePtr::Insert => {
            let (load, _) = s.begin_body_with_insert(slot)?;
            if load {
                let info = s.alloc_load(4, s.layout(sz::CLIP_INFO, 128))?;
                s.fixup_slot(slot, info)?;
                load_clip_info(s, info)?;
            }
        }
    }
    s.pop()
}

fn load_dyn_entity_defs(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    ty: usize,
) -> Result<()> {
    let width = s.pointer_bytes();
    let entity_def = s.layout(sz::DYN_ENTITY_DEF, 120);
    let count = s.u16_at(p, s.layout(0xc4, 392) + ty * 2)? as usize;
    let Some(defs) = s.plain_array(p, s.layout(0xc8, 400) + ty * width, 4, entity_def, count)?
    else {
        return Ok(());
    };
    for i in 0..count {
        let def = defs.at(i * entity_def);
        asset_ptr_at(s, links, AssetType::XModel, def.at(0x20))?;
        asset_ptr_at(s, links, AssetType::Fx, def.at(s.layout(0x28, 48)))?;
        asset_ptr_at(s, links, AssetType::PhysPreset, def.at(s.layout(0x2c, 56)))?;
        s.plain_array(def, s.layout(0x34, 72), 4, sz::DYN_ENTITY_HINGE, 1)?;
    }
    Ok(())
}

fn runtime_array(
    s: &mut ZoneStream<'_>,
    p: Ptr,
    field: usize,
    align: usize,
    elem: usize,
    count: usize,
) -> Result<()> {
    if s.begin_body(p.at(field))? {
        s.push(XFILE_BLOCK_RUNTIME)?;
        s.alloc_load(align, elem.saturating_mul(count))?;
        s.pop()?;
    }
    Ok(())
}

fastfile_iw4::map_trigger_layout!(
    ZoneStream<'_>,
    Result,
    Ptr,
    sz,
    crate::zone::MapEntsGeometry
);

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct MapEntsFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, s.layout(sz::MAP_ENTS, 192));
        entity_chars: usize = s.i32_at(p, s.layout(8, 16))?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[bytes((s.layout(4, 8), 1, entity_chars))] entity_string: Option<Ptr>;
            #[custom(load_map_triggers(s, p.at(s.layout(0xc, 24)))?)] triggers: crate::zone::MapEntsGeometry;
            #[custom(load_client_triggers(s, p.at(s.layout(0x24, 72)))?)] _client_triggers: ();
        }
    }
}

pub(super) fn load_mapents(s: &mut ZoneStream<'_>) -> Result<()> {
    s.walk_stage = "map_ents";
    let fields = MapEntsFields::read(s)?;
    s.record_map_ents(crate::zone::MapEntsGeometry {
        entity_string: fields.entity_string,
        entity_chars: fields.entity_chars,
        ..fields.triggers
    });
    Ok(())
}

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct ClientTriggersFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        {
            #[custom(load_map_triggers(s, p)?)] _triggers: crate::zone::MapEntsGeometry;
            #[custom(s.i32_at(p, 0)?.max(0) as usize)] trigger_count: usize;
            #[custom(s.u16_at(p, s.layout(0x18, 48))? as usize)] node_count: usize;
            #[array((s.layout(0x1c, 56), 4, sz::CLIENT_TRIGGER_AABB_NODE, node_count))] _nodes: Option<Ptr>;
            #[custom(s.u32_at(p, s.layout(0x20, 64))? as usize)] string_len: usize;
            #[bytes((s.layout(0x24, 72), 1, string_len))] _string: Option<Ptr>;
            #[array((s.layout(0x28, 80), 2, 2, trigger_count))] _strings: Option<Ptr>;
            #[bytes((s.layout(0x2c, 88), 1, trigger_count))] _flags: Option<Ptr>;
            #[array((s.layout(0x30, 96), 4, 12, trigger_count))] _origins: Option<Ptr>;
            #[array((s.layout(0x34, 104), 4, 4, trigger_count))] _radius: Option<Ptr>;
            #[array((s.layout(0x38, 112), 2, 2, trigger_count))] _ids: Option<Ptr>;
        }
    }
}

fn load_client_triggers(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    ClientTriggersFields::read(s, p).map(|_| ())
}

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct AddonMapEntsFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, s.layout(sz::ADDON_MAP_ENTS, 104));
        entity_chars: usize = s.i32_at(p, s.layout(8, 16))?.max(0) as usize;
        submodel_count: usize = s.u32_at(p, s.layout(40, 80))? as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[bytes((s.layout(4, 8), 1, entity_chars))] _entity_string: Option<Ptr>;
            #[custom(load_map_triggers(s, p.at(s.layout(0xc, 24)))?)] _triggers: crate::zone::MapEntsGeometry;
            #[custom(load_addon_clip_info(s, p)?)] _clip_info: ();
            #[custom(load_addon_cmodels(s, p, submodel_count)?)] _cmodels: Option<Ptr>;
            #[array((s.layout(48, 96), 4, sz::GFX_BRUSH_MODEL, submodel_count))] _brush_models: Option<Ptr>;
        }
    }
}

/// `AddonMapEnts`: the `MapEnts` head (name, entity string, triggers) plus a
/// shared `ClipInfo` and per-sub-model clip infos and brush models. Exists so
/// SP/SO zones (blocker at asset 0) walk past it.
pub(super) fn load_addonmapents(s: &mut ZoneStream<'_>) -> Result<()> {
    s.walk_stage = "addon_map_ents";
    AddonMapEntsFields::read(s).map(|_| ())
}

fn load_addon_clip_info(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    // The asset-level ClipInfo stays in VIRTUAL; only per-cmodel infos use TEMP.
    let slot = p.at(s.layout(36, 72));
    if s.begin_body(slot)? {
        let info = s.alloc_load(4, s.layout(sz::CLIP_INFO, 128))?;
        s.fixup_slot(slot, info)?;
        load_clip_info(s, info)?;
    }
    Ok(())
}

fn load_addon_cmodels(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let row = s.layout(sz::CMODEL2, 80);
    let models = s.plain_array(p, s.layout(44, 88), 4, row, count)?;
    if let Some(models) = models {
        for i in 0..count {
            load_clip_info_ptr(s, models.at(i * row + s.layout(28, 32)))?;
        }
    }
    Ok(models)
}
