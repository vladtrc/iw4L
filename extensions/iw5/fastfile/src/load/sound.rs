use super::{AssetLinkSink, asset_ptr_at, follow_name, load_asset_at_observed};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::wire::Iw5WireFormat;
use crate::zone::{Ptr, Result, XFILE_BLOCK_TEMP, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_sound_loaders!(iw5);
