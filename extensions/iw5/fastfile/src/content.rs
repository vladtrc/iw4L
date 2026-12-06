use crate::{AssetType, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneError, ZonePtr, ZoneStream};
use fastfile_iw4::content::{ContentPointer, ContentStream, load_shared_zone};
pub use fastfile_iw4::content::{XASSET_ENTRY_LEN, XASSET_LIST_LEN};
pub type ScriptStrings = fastfile_iw4::content::SharedScriptStrings<Ptr>;
pub type AssetTable = fastfile_iw4::content::SharedAssetTable<Ptr>;

pub trait AssetSink {
    fn set_script_strings(&mut self, strings: ScriptStrings);

    fn begin_assets(&mut self, count: usize) {
        let _ = count;
    }

    fn load_asset(
        &mut self,
        s: &mut ZoneStream<'_>,
        index: usize,
        ty: AssetType,
        slot: Ptr,
    ) -> Result<()>;
}

pub fn load_zone(s: &mut ZoneStream<'_>, sink: &mut dyn AssetSink) -> Result<AssetTable> {
    load_shared_zone(
        s,
        sink,
        |sink, strings, count| {
            sink.set_script_strings(strings);
            sink.begin_assets(count);
        },
        |sink, s, i, ty, slot| sink.load_asset(s, i, ty, slot),
    )
}

fastfile_iw4::impl_content_stream!(stage);
