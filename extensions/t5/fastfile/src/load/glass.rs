use super::{AssetLinkSink, always_array, asset_ptr_at};
use crate::asset_type::AssetType;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream};

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct GlassesFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, 0x38);
        count: usize = s.u32_at(p, 4)? as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_glass_rows(s, links, p.at(8), count)?)] _glasses: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct GlassFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        vertex_count: usize = s.u8_at(p, 0x3d)? as usize;
        {
            #[custom(load_glass_def(s, links, p)?)] _def: ();
            #[custom(always_array(s, p.at(0x40), 4, vertex_count * 8)?)] _vertices: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct GlassDefFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_glass_materials(s, links, p)?)] _materials: ();
            #[custom(load_glass_names(s, p)?)] _names: ();
            #[custom(load_glass_effects(s, links, p)?)] _effects: ();
        }
    }
}

pub(super) fn load_glasses(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    GlassesFields::read(s, links).map(|_| ())
}

fn load_glass_rows(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<()> {
    if let Some(glasses) = always_array(s, slot, 4, count * 0x7c)? {
        for i in 0..count {
            GlassFields::read(s, glasses.at(i * 0x7c), links)?;
        }
    }
    Ok(())
}

fn load_glass_def(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    if s.begin_body(p)? {
        let def = s.alloc_load(4, 0x3c)?;
        s.fixup_slot(p, def)?;
        GlassDefFields::read(s, def, links)?;
    }
    Ok(())
}

fn load_glass_materials(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<()> {
    for offset in [0x1c, 0x20, 0x24] {
        asset_ptr_at(s, links, AssetType::Material, p.at(offset))?;
    }
    Ok(())
}

fn load_glass_names(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    for offset in [0x28, 0x2c, 0x30] {
        s.follow_string(p, offset)?;
    }
    Ok(())
}

fn load_glass_effects(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    for offset in [0x34, 0x38] {
        asset_ptr_at(s, links, AssetType::Fx, p.at(offset))?;
    }
    Ok(())
}
