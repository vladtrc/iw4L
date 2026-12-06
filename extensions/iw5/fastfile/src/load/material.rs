use super::{AssetLinkSink, asset_ptr_at, begin_temp_body, follow_name};
use crate::asset_type::AssetType;
use crate::size::{self as sz, mtl_arg};
use crate::zone::{
    GfxImageGeometry, MaterialGeometry, Ptr, Result, TechniqueArgumentGeometry,
    TechniquePassGeometry, TechniqueSetGeometry, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream,
};

fastfile_iw4::impl_fastfile_material_loaders!(iw5);
