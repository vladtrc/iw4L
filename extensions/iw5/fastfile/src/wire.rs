use crate::{AssetType, MAX_XFILE_COUNT};

pub use fastfile_iw4::wire::{WirePointer, WireTableError};
pub type Iw5WireFormat = fastfile_iw4::wire::WireFormat<MAX_XFILE_COUNT>;
pub type WireAssetTable<'a> =
    fastfile_iw4::wire::SharedWireAssetTable<'a, AssetType, MAX_XFILE_COUNT>;

pub fn read_wire_asset_table(
    data: &[u8],
    format: Iw5WireFormat,
) -> Result<WireAssetTable<'_>, WireTableError> {
    fastfile_iw4::wire::read_wire_asset_table_with(
        data,
        format,
        AssetType::from_u32,
        AssetType::SndDriverGlobals as u32,
        true,
    )
}
