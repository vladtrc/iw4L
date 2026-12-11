use super::{AssetLinkSink, always_array, asset_ptr_at, follow_name, runtime_array};
use crate::ZonePtr;
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{ComWorldGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream};

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct ComWorldFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, sz::COM_WORLD);
        light_count: usize = s.u32_at(p, 8)? as usize;
        water_count: usize = s.u32_at(p, 32)? as usize;
        burn_count: usize = s.u32_at(p, 56)? as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_primary_lights(s, p, light_count)?)] primary_lights: Option<Ptr>;
            #[custom(always_array(s, p.at(36), 4, sz::COM_WATER_CELL * water_count)?)] _water_cells: Option<Ptr>;
            #[custom(load_burnable_cells(s, p, burn_count)?)] _burnable_cells: Option<Ptr>;
        }
    }
}

fn load_primary_lights(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let lights = always_array(s, p.at(12), 4, sz::COM_PRIMARY_LIGHT * count)?;
    if let Some(arr) = lights {
        for i in 0..count {
            follow_name(
                s,
                arr.at(i * sz::COM_PRIMARY_LIGHT),
                sz::COM_PRIMARY_LIGHT_DEF_NAME_OFF,
            )?;
        }
    }
    Ok(lights)
}

fn load_burnable_cells(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let cells = always_array(s, p.at(60), 4, sz::COM_BURNABLE_CELL * count)?;
    if let Some(arr) = cells {
        for i in 0..count {
            let cell = arr.at(i * sz::COM_BURNABLE_CELL);
            always_array(s, cell.at(8), 1, 32)?;
        }
    }
    Ok(cells)
}

pub(super) fn load_comworld(s: &mut ZoneStream<'_>) -> Result<()> {
    let fields = ComWorldFields::read(s)?;
    s.record_com_world(ComWorldGeometry {
        primary_lights: fields.primary_lights,
        primary_light_count: fields.light_count,
    });
    Ok(())
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct LightDefFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::GFX_LIGHT_DEF);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(matches!(s.ptr_at(p, 4)?, ZonePtr::Following | ZonePtr::Insert))] image_inline: bool;
            #[custom(asset_ptr_at(s, links, AssetType::Image, p.at(4))?)] _image: ();
            #[custom(record_light_def(s, p, image_inline)?)] _geometry: ();
        }
    }
}

pub(super) fn load_light_def(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    LightDefFields::read(s, links).map(|_| ())
}

fn record_light_def(s: &mut ZoneStream<'_>, p: Ptr, image_inline: bool) -> Result<()> {
    let name = match s.ptr_at(p, 0)? {
        ZonePtr::Offset(n) => Some(s.resolve_alias(n)),
        _ => None,
    };
    let (attenuation_image_name, attenuation_width) = if image_inline {
        s.latest_image()
            .map(|img| (img.name, Some(img.width)))
            .unwrap_or((None, None))
    } else if let ZonePtr::Offset(img) = s.ptr_at(p, 4)? {
        let img = s.resolve_alias(img);
        let name = match s.ptr_at(img, sz::GFX_IMAGE_NAME_OFF)? {
            ZonePtr::Offset(n) => Some(s.resolve_alias(n)),
            _ => None,
        };
        (name, Some(s.u16_at(img, 20)?))
    } else {
        (None, None)
    };
    s.record_light_def(crate::zone::GfxLightDefGeometry {
        name,
        attenuation_image_name,
        attenuation_width,
        attenuation_sampler: s.u8_at(p, 8)?,
        lmap_lookup_start: s.i32_at(p, 12)?,
    })
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct GameWorldFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, sz::GAME_WORLD_MP);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_path_data(s, p.at(sz::PATH_DATA_OFF))?)] _path_data: ();
        }
    }
}

pub(super) fn load_game_world_mp(s: &mut ZoneStream<'_>) -> Result<()> {
    GameWorldFields::read(s).map(|_| ())
}

/// `GameWorldSp`: same `{ name, PathData }` shell as the MP variant (OAT
/// `GameWorldSp.txt` walks the identical `PathData`, including the
/// `nodeCount + 128` overallocation).
pub(super) fn load_game_world_sp(s: &mut ZoneStream<'_>) -> Result<()> {
    GameWorldFields::read(s).map(|_| ())
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct PathDataFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        node_count: usize = s.u32_at(p, 0)? as usize;
        node_alloc: usize = node_count + 128;
        vis_bytes: usize = s.i32_at(p, 24)?.max(0) as usize;
        node_tree_count: usize = s.i32_at(p, 32)?.max(0) as usize;
        {
            #[custom(load_path_nodes(s, p, node_alloc)?)] _nodes: ();
            #[custom(runtime_array(s, p.at(8), 16, sz::PATH_BASE_NODE * node_alloc)?)] _base_nodes: Option<Ptr>;
            #[custom(always_array(s, p.at(16), 2, 2 * node_count)?)] _node_indices: Option<Ptr>;
            #[custom(always_array(s, p.at(20), 2, 2 * node_count)?)] _node_ids: Option<Ptr>;
            #[custom(always_array(s, p.at(28), 1, vis_bytes)?)] _vis: Option<Ptr>;
            #[custom(load_path_node_trees(s, p, node_tree_count)?)] _trees: Option<Ptr>;
        }
    }
}

fn load_path_data(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    PathDataFields::read(s, p).map(|_| ())
}

fn load_path_nodes(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<()> {
    if let Some(nodes) = always_array(s, p.at(4), 4, sz::PATH_NODE * count)? {
        for i in 0..count {
            let node = nodes.at(i * sz::PATH_NODE);
            let link_count = s.u16_at(node, sz::PATH_NODE_TOTAL_LINK_COUNT_OFF)? as usize;
            always_array(
                s,
                node.at(sz::PATH_NODE_LINKS_OFF),
                4,
                sz::PATH_LINK * link_count,
            )?;
        }
    }
    Ok(())
}

fn load_path_node_trees(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let trees = always_array(s, p.at(36), 4, sz::PATH_NODE_TREE * count)?;
    if let Some(trees) = trees {
        for i in 0..count {
            load_path_node_tree(s, trees.at(i * sz::PATH_NODE_TREE))?;
        }
    }
    Ok(trees)
}

fn load_path_node_tree(s: &mut ZoneStream<'_>, tree: Ptr) -> Result<()> {
    let axis = s.i32_at(tree, 0)?;
    let info = tree.at(8);
    if axis < 0 {
        let node_count = s.i32_at(info, 0)?.max(0) as usize;
        always_array(s, info.at(4), 2, 2 * node_count)?;
    } else {
        for i in 0..2 {
            let slot = info.at(i * 4);
            if s.begin_body(slot)? {
                let child = s.alloc_load(4, sz::PATH_NODE_TREE)?;
                s.fixup_slot(slot, child)?;
                load_path_node_tree(s, child)?;
            }
        }
    }
    Ok(())
}
