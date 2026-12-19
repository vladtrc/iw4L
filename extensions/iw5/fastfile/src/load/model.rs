use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    Ptr, Result, XFILE_BLOCK_INDEX, XFILE_BLOCK_VERTEX, XFILE_BLOCK_VIRTUAL, XModelGeometry,
    ZonePtr, ZoneStream,
};

fastfile_iw4::impl_fastfile_model_loaders!(iw5);

pub(super) fn load_xmodel_surfs(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    let _ = links;
    s.walk_stage = "xmodel_surfs";
    let p = s.alloc_load(4, s.layout(sz::XMODEL_SURFS, 48))?;
    let insert_slot = s.insert_slot_bound_to(p);
    let num_surfs = s.u16_at(p, s.layout(8, 16))? as usize;
    let surfs_off = s.layout(4, 8);
    let xsurface = s.layout(sz::XSURFACE, 88);
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    let surfaces = if s.begin_body(p.at(surfs_off))? {
        let arr = s.alloc_load(4, xsurface * num_surfs)?;
        s.fixup_slot(p.at(surfs_off), arr)?;
        for i in 0..num_surfs {
            load_xsurface(s, arr.at(i * xsurface))?;
        }
        Some(arr)
    } else {
        match s.ptr_at(p, surfs_off)? {
            ZonePtr::Offset(arr) => Some(s.resolve_alias(arr)),
            _ => None,
        }
    };
    s.record_xmodel_surfs_array(surfaces);
    s.record_xmodel_surfs_name(match s.ptr_at(p, 0)? {
        ZonePtr::Offset(name) => Some(s.resolve_alias(name)),
        _ => None,
    });
    if let Some(slot) = insert_slot {
        s.publish_xmodel_surfs_insert(slot, surfaces)?;
    }
    s.pop()
}
