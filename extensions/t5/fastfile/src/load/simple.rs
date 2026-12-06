use super::{AssetLinkSink, always_array, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{MapEntsGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_simple_loaders!(t5);

pub(super) fn load_ddl(s: &mut ZoneStream<'_>) -> Result<()> {
    let root = s.alloc_load(4, 8)?;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, root, 0)?;
    let mut slot = root.at(4);
    while let Some(def) = always_array(s, slot, 4, 28)? {
        let count = s.u32_at(def, 12)? as usize;
        if let Some(structs) = always_array(s, def.at(8), 4, count * 16)? {
            for i in 0..count {
                let structure = structs.at(i * 16);
                follow_name(s, structure, 0)?;
                let members = s.u32_at(structure, 8)? as usize;
                if let Some(array) = always_array(s, structure.at(12), 4, members * 48)? {
                    for j in 0..members {
                        follow_name(s, array.at(j * 48), 0)?;
                    }
                }
            }
        }
        let count = s.u32_at(def, 20)? as usize;
        if let Some(enums) = always_array(s, def.at(16), 4, count * 12)? {
            for i in 0..count {
                let enumeration = enums.at(i * 12);
                follow_name(s, enumeration, 0)?;
                let members = s.u32_at(enumeration, 4)? as usize;
                if let Some(array) = always_array(s, enumeration.at(8), 4, members * 4)? {
                    for j in 0..members {
                        follow_name(s, array.at(j * 4), 0)?;
                    }
                }
            }
        }
        slot = def.at(24);
    }
    s.pop()
}

pub(super) fn load_map_ents(s: &mut ZoneStream<'_>) -> Result<()> {
    let p = s.alloc_load(4, sz::MAP_ENTS)?;
    let num_chars = s.i32_at(p, 8)?.max(0) as usize;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    let entity_string = always_array(s, p.at(4), 1, num_chars)?;
    s.pop()?;
    s.record_map_ents(MapEntsGeometry {
        entity_string,
        entity_chars: num_chars,
    });
    Ok(())
}

/// `XGlobals`: video/resolution globals. Pointer-free scalar block.
pub(super) fn load_xglobals(s: &mut ZoneStream<'_>) -> Result<()> {
    let p = s.alloc_load(4, sz::XGLOBALS)?;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    s.pop()
}

/// `EmblemSet`: layer/category/icon/background tables. Icons hold `Image`
/// pointers, backgrounds `Material` pointers; categories are string pairs.
pub(super) fn load_emblem_set(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    let p = s.alloc_load(4, sz::EMBLEM_SET)?;
    let layer_count = s.i32_at(p, 4)?.max(0) as usize;
    let category_count = s.i32_at(p, 12)?.max(0) as usize;
    let icon_count = s.i32_at(p, 20)?.max(0) as usize;
    let background_count = s.i32_at(p, 28)?.max(0) as usize;
    let background_lookup_count = s.i32_at(p, 36)?.max(0) as usize;

    s.push(XFILE_BLOCK_VIRTUAL)?;
    always_array(s, p.at(8), 4, sz::EMBLEM_LAYER * layer_count)?;
    if let Some(categories) = always_array(s, p.at(16), 4, sz::EMBLEM_CATEGORY * category_count)? {
        for i in 0..category_count {
            let row = categories.at(i * sz::EMBLEM_CATEGORY);
            follow_name(s, row, 0)?;
            follow_name(s, row, 4)?;
        }
    }
    if let Some(icons) = always_array(s, p.at(24), 4, sz::EMBLEM_ICON * icon_count)? {
        for i in 0..icon_count {
            let row = icons.at(i * sz::EMBLEM_ICON);
            asset_ptr_at(s, links, AssetType::Image, row.at(0))?;
            follow_name(s, row, 4)?;
        }
    }
    if let Some(backgrounds) =
        always_array(s, p.at(32), 4, sz::EMBLEM_BACKGROUND * background_count)?
    {
        for i in 0..background_count {
            let row = backgrounds.at(i * sz::EMBLEM_BACKGROUND);
            asset_ptr_at(s, links, AssetType::Material, row.at(0))?;
            follow_name(s, row, 4)?;
        }
    }
    always_array(s, p.at(40), 2, 2 * background_lookup_count)?;
    s.pop()
}
