use crate::asset_type::AssetType;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneError, ZonePtr, ZoneStream};

/// Pointer classification needed by the shared content parser.
pub enum ContentPointer<P> {
    Null,
    Offset(P),
    Inline,
}

/// Format-specific stream operations used to parse XAssetList contents.
pub trait ContentStream {
    type Pointer: ContentSlot;
    type Error;
    type AssetType;

    const VIRTUAL_BLOCK: usize;

    fn pointer_bytes(&self) -> usize;
    fn read_raw(&mut self, size: usize) -> core::result::Result<&[u8], Self::Error>;
    fn decode_pointer(
        &self,
        raw: u64,
    ) -> core::result::Result<ContentPointer<Self::Pointer>, Self::Error>;
    fn push(&mut self, block: usize) -> core::result::Result<(), Self::Error>;
    fn pop(&mut self) -> core::result::Result<(), Self::Error>;
    fn alloc_load(
        &mut self,
        align: usize,
        size: usize,
    ) -> core::result::Result<Self::Pointer, Self::Error>;
    fn ptr_at(
        &self,
        p: Self::Pointer,
        off: usize,
    ) -> core::result::Result<ContentPointer<Self::Pointer>, Self::Error>;
    fn u32_at(&self, p: Self::Pointer, off: usize) -> core::result::Result<u32, Self::Error>;
    fn resolve_alias(&self, p: Self::Pointer) -> Self::Pointer;
    fn note_offset(&mut self, p: Self::Pointer);
    fn cstr(&self, p: Self::Pointer) -> core::result::Result<&str, Self::Error>;
    fn begin_body(&mut self, p: Self::Pointer) -> core::result::Result<bool, Self::Error>;
    fn load_string(&mut self) -> core::result::Result<Self::Pointer, Self::Error>;
    fn write_resolved_pointer(
        &mut self,
        p: Self::Pointer,
        off: usize,
        target: Option<Self::Pointer>,
    ) -> core::result::Result<(), Self::Error>;
    fn decode_type(raw: u32) -> core::result::Result<Self::AssetType, Self::Error>;
    fn no_block() -> Self::Error;
    fn bad_index(index: usize, count: usize) -> Self::Error;
}

pub const XASSET_LIST_LEN: usize = 16;

pub const XASSET_ENTRY_LEN: usize = 8;

pub type ScriptStrings = SharedScriptStrings<Ptr>;
pub type AssetTable = SharedAssetTable<Ptr>;

#[derive(Clone, Copy, Debug)]
pub struct SharedScriptStrings<P> {
    array: Option<P>,
    count: usize,
}

impl<P: Copy> Default for SharedScriptStrings<P> {
    fn default() -> Self {
        Self {
            array: None,
            count: 0,
        }
    }
}

impl<P: Copy> SharedScriptStrings<P> {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn array(&self) -> Option<P> {
        self.array
    }

    pub fn get<'s>(&self, s: &'s impl ContentStream<Pointer = P>, i: u16) -> Option<&'s str> {
        let arr = self.array?;
        if i as usize >= self.count {
            return None;
        }
        match s.ptr_at(arr, i as usize * s.pointer_bytes()).ok()? {
            ContentPointer::Offset(p) => s.cstr(s.resolve_alias(p)).ok(),
            ContentPointer::Null => Some(""),
            _ => None,
        }
    }
}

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

#[derive(Clone, Copy, Debug)]
pub struct SharedAssetTable<P> {
    pointer_bytes: usize,
    pub strings: SharedScriptStrings<P>,
    array: Option<P>,
    count: usize,
}

impl<P: Copy> Default for SharedAssetTable<P> {
    fn default() -> Self {
        Self {
            pointer_bytes: 0,
            strings: SharedScriptStrings::default(),
            array: None,
            count: 0,
        }
    }
}

impl<P: Copy> SharedAssetTable<P> {
    pub fn count(&self) -> usize {
        self.count
    }

    pub fn array(&self) -> Option<P> {
        self.array
    }

    pub fn kind<S: ContentStream<Pointer = P>>(
        &self,
        s: &S,
        i: usize,
    ) -> core::result::Result<S::AssetType, S::Error> {
        let arr = self.array.ok_or_else(S::no_block)?;
        if i >= self.count {
            return Err(S::bad_index(i, self.count));
        }
        S::decode_type(s.u32_at(arr, i * 2 * self.pointer_bytes)?)
    }

    pub fn slot(&self, i: usize) -> Option<P>
    where
        P: ContentSlot,
    {
        let arr = self.array?;
        (i < self.count)
            .then(|| arr.content_offset(i * 2 * self.pointer_bytes + self.pointer_bytes))
    }
}

pub trait ContentSlot: Copy {
    fn content_offset(self, delta: usize) -> Self;
}

pub fn open_shared_asset_table<S: ContentStream>(
    s: &mut S,
) -> core::result::Result<SharedAssetTable<S::Pointer>, S::Error> {
    let width = s.pointer_bytes();
    let head = s.read_raw(4 * width)?;
    let rd = |o: usize| u32::from_le_bytes([head[o], head[o + 1], head[o + 2], head[o + 3]]);
    let string_count = rd(0) as usize;
    let ptr = |off| {
        if width == 4 {
            u64::from(rd(off))
        } else {
            u64::from_le_bytes(head[off..off + 8].try_into().unwrap())
        }
    };
    let strings_raw = ptr(width);
    let asset_count = rd(2 * width) as usize;
    let assets_raw = ptr(3 * width);
    let strings_ptr = s.decode_pointer(strings_raw)?;
    let assets_ptr = s.decode_pointer(assets_raw)?;

    s.push(S::VIRTUAL_BLOCK)?;

    let strings = load_script_strings(s, strings_ptr, string_count)?;

    let array = if matches!(assets_ptr, ContentPointer::Null) {
        None
    } else {
        Some(s.alloc_load(4, 2 * width * asset_count)?)
    };

    Ok(SharedAssetTable {
        pointer_bytes: width,
        strings,
        array,
        count: if array.is_some() { asset_count } else { 0 },
    })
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

pub fn load_shared_zone<S: ContentStream, T: ?Sized>(
    s: &mut S,
    sink: &mut T,
    begin: impl FnOnce(&mut T, SharedScriptStrings<S::Pointer>, usize),
    mut load: impl FnMut(
        &mut T,
        &mut S,
        usize,
        S::AssetType,
        S::Pointer,
    ) -> core::result::Result<(), S::Error>,
) -> core::result::Result<SharedAssetTable<S::Pointer>, S::Error> {
    let table = open_shared_asset_table(s)?;
    begin(sink, table.strings, table.count());
    for i in 0..table.count() {
        let ty = table.kind(s, i)?;
        let slot = table.slot(i).ok_or_else(S::no_block)?;
        load(sink, s, i, ty, slot)?;
    }
    s.pop()?;
    Ok(table)
}

fn load_script_strings<S: ContentStream>(
    s: &mut S,
    p: ContentPointer<S::Pointer>,
    count: usize,
) -> core::result::Result<SharedScriptStrings<S::Pointer>, S::Error> {
    if matches!(p, ContentPointer::Null) || count == 0 {
        return Ok(SharedScriptStrings::default());
    }

    let width = s.pointer_bytes();
    let arr = s.alloc_load(4, width * count)?;
    for i in 0..count {
        let resolved = match s.ptr_at(arr, i * width)? {
            ContentPointer::Null => None,
            ContentPointer::Offset(q) => {
                s.note_offset(q);
                Some(s.resolve_alias(q))
            }
            _ => {
                s.begin_body(arr.content_offset(i * width))?;
                Some(s.load_string()?)
            }
        };
        s.write_resolved_pointer(arr, i * width, resolved)?;
    }

    Ok(SharedScriptStrings {
        array: Some(arr),
        count,
    })
}

impl ContentSlot for Ptr {
    fn content_offset(self, delta: usize) -> Self {
        self.at(delta)
    }
}

/// Common adapter from native zone streams to the shared asset-table walk.
/// IW5 adds a stage label to its offset error; pointer width is provided by
/// each stream itself.
#[macro_export]
macro_rules! impl_content_stream {
    ($($stage:ident)?) => {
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
            $( $stage: "asset_table", )?
        }
    }
}
    };
}

crate::impl_content_stream!();
