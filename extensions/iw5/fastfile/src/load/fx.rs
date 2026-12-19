use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size::{self as sz, fx_elem};
use crate::zone::{FxEffectDefGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_fx_loaders!(iw5);

pub(super) fn load_impact_fx(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    let p = s.alloc_load(4, s.layout(sz::FX_IMPACT_TABLE, 16))?;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    if s.begin_body(p.at(s.layout(4, 8)))? {
        let width = s.pointer_bytes();
        let entry = s.layout(sz::FX_IMPACT_ENTRY, 280);
        let arr = s.alloc_load(4, entry * 15)?;
        for i in 0..15 {
            let e = arr.at(i * entry);
            for j in 0..sz::SURF_TYPE_NUM {
                asset_ptr_at(s, links, AssetType::Fx, e.at(j * width))?;
            }
            for j in 0..4 {
                asset_ptr_at(
                    s,
                    links,
                    AssetType::Fx,
                    e.at(sz::SURF_TYPE_NUM * width + j * width),
                )?;
            }
        }
    }
    s.pop()
}

pub(super) fn load_surface_fx(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    let p = s.alloc_load(4, s.layout(sz::SURFACE_FX_TABLE, 16))?;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    if s.begin_body(p.at(s.layout(4, 8)))? {
        let width = s.pointer_bytes();
        let entry = s.layout(sz::SURFACE_FX_ENTRY, 248);
        let arr = s.alloc_load(4, entry * 6)?;
        for i in 0..6 {
            let e = arr.at(i * entry);
            for j in 0..sz::SURF_TYPE_NUM {
                asset_ptr_at(s, links, AssetType::Fx, e.at(j * width))?;
            }
        }
    }
    s.pop()
}
