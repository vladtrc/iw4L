use crate::{AssetType, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneError, ZonePtr, ZoneStream};
use fastfile_iw4::content::{
    ContentPointer, ContentStream, load_shared_zone, open_shared_asset_table,
};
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

pub fn open_asset_table(s: &mut ZoneStream<'_>) -> Result<AssetTable> {
    open_shared_asset_table(s)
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

fn classify(p: ZonePtr) -> ContentPointer<Ptr> {
    match p {
        ZonePtr::Null => ContentPointer::Null,
        ZonePtr::Offset(p) => ContentPointer::Offset(p),
        _ => ContentPointer::Inline,
    }
}

impl ContentStream for ZoneStream<'_> {
    type Pointer = Ptr;
    type Error = ZoneError;
    type AssetType = AssetType;
    const VIRTUAL_BLOCK: usize = XFILE_BLOCK_VIRTUAL;
    fn pointer_bytes(&self) -> usize {
        self.pointer_bytes()
    }
    fn read_raw(&mut self, size: usize) -> Result<&[u8]> {
        self.read_raw(size)
    }
    fn decode_pointer(&self, raw: u64) -> Result<ContentPointer<Ptr>> {
        self.decode_pointer(raw).map(classify)
    }
    fn push(&mut self, block: usize) -> Result<()> {
        self.push(block)
    }
    fn pop(&mut self) -> Result<()> {
        self.pop()
    }
    fn alloc_load(&mut self, align: usize, size: usize) -> Result<Ptr> {
        self.alloc_load(align, size)
    }
    fn ptr_at(&self, p: Ptr, off: usize) -> Result<ContentPointer<Ptr>> {
        self.ptr_at(p, off).map(classify)
    }
    fn u32_at(&self, p: Ptr, off: usize) -> Result<u32> {
        self.u32_at(p, off)
    }
    fn resolve_alias(&self, p: Ptr) -> Ptr {
        self.resolve_alias(p)
    }
    fn note_offset(&mut self, p: Ptr) {
        self.note_offset(p)
    }
    fn cstr(&self, p: Ptr) -> Result<&str> {
        self.cstr(p)
    }
    fn begin_body(&mut self, p: Ptr) -> Result<bool> {
        self.begin_body(p)
    }
    fn load_string(&mut self) -> Result<Ptr> {
        self.load_string()
    }
    fn write_resolved_pointer(&mut self, p: Ptr, off: usize, target: Option<Ptr>) -> Result<()> {
        let encoded = target.map_or(0, ZonePtr::encode_offset);
        self.write_pointer_at(p, off, u64::from(encoded))
    }
    fn decode_type(raw: u32) -> Result<AssetType> {
        AssetType::from_u32(raw).ok_or(ZoneError::UnknownAssetType(raw))
    }
    fn no_block() -> ZoneError {
        ZoneError::NoBlockPushed
    }
    fn bad_index(index: usize, count: usize) -> ZoneError {
        ZoneError::BadOffset {
            block: XFILE_BLOCK_VIRTUAL,
            offset: index,
            size: count,
            stage: "asset_table",
        }
    }
}
