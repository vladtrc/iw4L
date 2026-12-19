use super::{AssetLinkSink, asset_ptr_at};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream};

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct TracerFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, s.layout(sz::TRACER_DEF, 120));
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(s.layout(4, 8)))?)] _material: ();
        }
    }
}

pub(super) fn load_tracer(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    TracerFields::read(s, links).map(|_| ())
}
