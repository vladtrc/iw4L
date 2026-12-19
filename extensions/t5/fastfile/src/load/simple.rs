use super::{AssetLinkSink, always_array, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{MapEntsGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_simple_loaders!(t5);

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct DdlFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, 8);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_ddl_definitions(s, p.at(4))?)] _definitions: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct DdlDefinitionFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        struct_count: usize = s.u32_at(p, 12)? as usize;
        enum_count: usize = s.u32_at(p, 20)? as usize;
        {
            #[custom(load_ddl_structures(s, p.at(8), struct_count)?)] _structures: ();
            #[custom(load_ddl_enumerations(s, p.at(16), enum_count)?)] _enumerations: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct DdlStructureFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        member_count: usize = s.u32_at(p, 8)? as usize;
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_ddl_member_names(s, p.at(12), 48, member_count)?)] _members: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct DdlEnumerationFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        member_count: usize = s.u32_at(p, 4)? as usize;
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_ddl_member_names(s, p.at(8), 4, member_count)?)] _members: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct MapEntsFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, sz::MAP_ENTS);
        char_count: usize = s.i32_at(p, 8)?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(always_array(s, p.at(4), 1, char_count)?)] entity_string: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct XGlobalsFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, sz::XGLOBALS);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct EmblemSetFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::EMBLEM_SET);
        layer_count: usize = s.i32_at(p, 4)?.max(0) as usize;
        category_count: usize = s.i32_at(p, 12)?.max(0) as usize;
        icon_count: usize = s.i32_at(p, 20)?.max(0) as usize;
        background_count: usize = s.i32_at(p, 28)?.max(0) as usize;
        background_lookup_count: usize = s.i32_at(p, 36)?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[custom(always_array(s, p.at(8), 4, sz::EMBLEM_LAYER * layer_count)?)] _layers: Option<Ptr>;
            #[custom(load_emblem_categories(s, p.at(16), category_count)?)] _categories: ();
            #[custom(load_emblem_assets(s, links, p.at(24), sz::EMBLEM_ICON, icon_count, AssetType::Image)?)] _icons: ();
            #[custom(load_emblem_assets(s, links, p.at(32), sz::EMBLEM_BACKGROUND, background_count, AssetType::Material)?)] _backgrounds: ();
            #[custom(always_array(s, p.at(40), 2, 2 * background_lookup_count)?)] _background_lookup: Option<Ptr>;
        }
    }
}

pub(super) fn load_ddl(s: &mut ZoneStream<'_>) -> Result<()> {
    DdlFields::read(s).map(|_| ())
}

fn load_ddl_definitions(s: &mut ZoneStream<'_>, mut slot: Ptr) -> Result<()> {
    while let Some(def) = always_array(s, slot, 4, 28)? {
        DdlDefinitionFields::read(s, def)?;
        slot = def.at(24);
    }
    Ok(())
}

fn load_ddl_structures(s: &mut ZoneStream<'_>, slot: Ptr, count: usize) -> Result<()> {
    if let Some(structures) = always_array(s, slot, 4, count * 16)? {
        for i in 0..count {
            DdlStructureFields::read(s, structures.at(i * 16))?;
        }
    }
    Ok(())
}

fn load_ddl_enumerations(s: &mut ZoneStream<'_>, slot: Ptr, count: usize) -> Result<()> {
    if let Some(enumerations) = always_array(s, slot, 4, count * 12)? {
        for i in 0..count {
            DdlEnumerationFields::read(s, enumerations.at(i * 12))?;
        }
    }
    Ok(())
}

fn load_ddl_member_names(
    s: &mut ZoneStream<'_>,
    slot: Ptr,
    stride: usize,
    count: usize,
) -> Result<()> {
    if let Some(members) = always_array(s, slot, 4, count * stride)? {
        for i in 0..count {
            follow_name(s, members.at(i * stride), 0)?;
        }
    }
    Ok(())
}

pub(super) fn load_map_ents(s: &mut ZoneStream<'_>) -> Result<()> {
    let fields = MapEntsFields::read(s)?;
    s.record_map_ents(MapEntsGeometry {
        entity_string: fields.entity_string,
        entity_chars: fields.char_count,
    });
    Ok(())
}

/// `XGlobals`: video/resolution globals. Pointer-free scalar block.
pub(super) fn load_xglobals(s: &mut ZoneStream<'_>) -> Result<()> {
    XGlobalsFields::read(s).map(|_| ())
}

/// `EmblemSet`: layer/category/icon/background tables. Icons hold `Image`
/// pointers, backgrounds `Material` pointers; categories are string pairs.
pub(super) fn load_emblem_set(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    EmblemSetFields::read(s, links).map(|_| ())
}

fn load_emblem_categories(s: &mut ZoneStream<'_>, slot: Ptr, count: usize) -> Result<()> {
    if let Some(categories) = always_array(s, slot, 4, sz::EMBLEM_CATEGORY * count)? {
        for i in 0..count {
            let row = categories.at(i * sz::EMBLEM_CATEGORY);
            follow_name(s, row, 0)?;
            follow_name(s, row, 4)?;
        }
    }
    Ok(())
}

fn load_emblem_assets(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    stride: usize,
    count: usize,
    ty: AssetType,
) -> Result<()> {
    if let Some(rows) = always_array(s, slot, 4, stride * count)? {
        for i in 0..count {
            let row = rows.at(i * stride);
            asset_ptr_at(s, links, ty, row)?;
            follow_name(s, row, 4)?;
        }
    }
    Ok(())
}
