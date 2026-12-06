use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    ComWorldGeometry, GfxLightDefGeometry, Ptr, Result, XFILE_BLOCK_RUNTIME, XFILE_BLOCK_VIRTUAL,
    ZonePtr, ZoneStream,
};

fastfile_iw4::impl_fastfile_world_loaders!(iw5);
