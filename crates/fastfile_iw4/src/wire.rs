use crate::{AssetType, MAX_XFILE_COUNT, Ptr, XFILE_BLOCK_VIRTUAL};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// Pointer width with the format-specific number of XFile blocks.
pub enum WireFormat<const BLOCK_COUNT: usize> {
    X86,
    X64,
}

pub type Iw4WireFormat = WireFormat<MAX_XFILE_COUNT>;

impl<const BLOCK_COUNT: usize> WireFormat<BLOCK_COUNT> {
    pub const fn pointer_bytes(self) -> usize {
        match self {
            Self::X86 => 4,
            Self::X64 => 8,
        }
    }
    pub const fn name(self) -> &'static str {
        match self {
            Self::X86 => "x86",
            Self::X64 => "x64",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WirePointer {
    Null,
    Following,
    Insert,
    Offset(Ptr),
}

impl WirePointer {
    pub fn decode<const N: usize>(raw: u64, format: WireFormat<N>) -> Option<Self> {
        let following = match format {
            WireFormat::X86 => u64::from(u32::MAX),
            WireFormat::X64 => u64::MAX,
        };
        if raw == 0 {
            Some(Self::Null)
        } else if raw == following {
            Some(Self::Following)
        } else if raw == following - 1 {
            Some(Self::Insert)
        } else {
            let packed = u32::try_from(raw.checked_sub(1)?).ok()?;
            let block = (packed >> 28) as u8;
            ((block as usize) < N).then_some(Self::Offset(Ptr {
                block,
                offset: packed & 0x0fff_ffff,
            }))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireTableError {
    Truncated { at: usize, needed: usize },
    InvalidCountPointer { at: usize },
    InvalidPointer { at: usize, raw: u64 },
    BlockBounds { at: usize },
    UnknownAssetType { at: usize, raw: u32 },
    UnterminatedString { at: usize },
    TrailingEmptyData { at: usize },
}

impl core::fmt::Display for WireTableError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Truncated { at, needed } => {
                write!(f, "truncated at {at}: needed {needed} bytes")
            }
            Self::InvalidCountPointer { at } => write!(f, "count/pointer disagree at {at}"),
            Self::InvalidPointer { at, raw } => write!(f, "undecodable pointer {raw:#x} at {at}"),
            Self::BlockBounds { at } => write!(f, "table overruns its block at {at}"),
            Self::UnknownAssetType { at, raw } => {
                write!(f, "unknown asset pool id {raw:#x} at {at}")
            }
            Self::UnterminatedString { at } => write!(f, "unterminated string at {at}"),
            Self::TrailingEmptyData { at } => write!(f, "empty table with payload left at {at}"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct SharedWireAssetTable<'a, T, const N: usize> {
    format: WireFormat<N>,
    decode_type: fn(u32) -> Option<T>,
    pub string_count: usize,
    pub asset_count: usize,
    pub bodies_offset: usize,
    entries: &'a [u8],
    string_slots: &'a [u8],
    string_data: &'a [u8],
}

pub type WireAssetTable<'a> = SharedWireAssetTable<'a, AssetType, MAX_XFILE_COUNT>;

impl<T, const N: usize> SharedWireAssetTable<'_, T, N> {
    pub fn format(&self) -> WireFormat<N> {
        self.format
    }

    pub fn script_strings(&self) -> impl Iterator<Item = &[u8]> + '_ {
        let mut inline = 0;
        self.string_slots
            .chunks_exact(self.format.pointer_bytes())
            .map(move |slot| {
                let start = match pointer(slot, 0, self.format).unwrap() {
                    WirePointer::Null => return &[][..],
                    WirePointer::Following => inline,
                    WirePointer::Offset(p) => p.offset as usize - self.string_slots.len(),
                    WirePointer::Insert => unreachable!("validated script-string pointer"),
                };
                let len = self.string_data[start..]
                    .iter()
                    .position(|b| *b == 0)
                    .unwrap();
                if matches!(
                    pointer(slot, 0, self.format).unwrap(),
                    WirePointer::Following
                ) {
                    inline = start + len + 1;
                }
                &self.string_data[start..start + len]
            })
    }

    pub fn kinds(&self) -> impl Iterator<Item = T> + '_ {
        self.entries
            .chunks_exact(2 * self.format.pointer_bytes())
            .map(|entry| {
                (self.decode_type)(u32::from_le_bytes(entry[..4].try_into().unwrap())).unwrap()
            })
    }
}

fn bytes(data: &[u8], at: usize, needed: usize) -> Result<&[u8], WireTableError> {
    data.get(at..at.saturating_add(needed))
        .ok_or(WireTableError::Truncated { at, needed })
}

fn count(data: &[u8], at: usize) -> Result<usize, WireTableError> {
    Ok(u32::from_le_bytes(bytes(data, at, 4)?.try_into().unwrap()) as usize)
}

fn pointer<const N: usize>(
    data: &[u8],
    at: usize,
    format: WireFormat<N>,
) -> Result<WirePointer, WireTableError> {
    let mut raw = [0; 8];
    raw[..format.pointer_bytes()].copy_from_slice(bytes(data, at, format.pointer_bytes())?);
    let raw = u64::from_le_bytes(raw);
    WirePointer::decode(raw, format).ok_or(WireTableError::InvalidPointer { at, raw })
}

pub fn read_wire_asset_table(
    data: &[u8],
    format: Iw4WireFormat,
) -> Result<WireAssetTable<'_>, WireTableError> {
    read_wire_asset_table_with(
        data,
        format,
        AssetType::from_u32,
        AssetType::SndDriverGlobals as u32,
        false,
    )
}

/// Read and validate tables for formats sharing the IW packed-pointer layout.
pub fn read_wire_asset_table_with<T, const N: usize>(
    data: &[u8],
    format: WireFormat<N>,
    decode_type: fn(u32) -> Option<T>,
    unchecked_asset_type: u32,
    allow_empty_following: bool,
) -> Result<SharedWireAssetTable<'_, T, N>, WireTableError> {
    let head = 8 + 4 * N;
    bytes(data, 0, head)?;
    let width = format.pointer_bytes();
    let block_size = |block: usize| count(data, 8 + 4 * block);
    let string_count = count(data, head)?;
    let asset_count = count(data, head + 2 * width)?;
    for (at, count) in [
        (head + width, string_count),
        (head + 3 * width, asset_count),
    ] {
        match (count, pointer(data, at, format)?) {
            (0, WirePointer::Null) | (1.., WirePointer::Following) => {}
            (0, WirePointer::Following) if allow_empty_following => {}
            _ => return Err(WireTableError::InvalidCountPointer { at }),
        }
    }
    let virtual_size = block_size(XFILE_BLOCK_VIRTUAL)?;
    let mut cursor = head + 4 * width;
    let strings_size = string_count
        .checked_mul(width)
        .ok_or(WireTableError::BlockBounds { at: cursor })?;
    if strings_size > virtual_size {
        return Err(WireTableError::BlockBounds { at: cursor });
    }
    bytes(data, cursor, strings_size)?;
    let slots = cursor;
    cursor += strings_size;
    let mut virtual_end = strings_size;
    for i in 0..string_count {
        let at = slots + i * width;
        match pointer(data, at, format)? {
            WirePointer::Null => {}
            WirePointer::Following => {
                let length = data[cursor..]
                    .iter()
                    .position(|b| *b == 0)
                    .ok_or(WireTableError::UnterminatedString { at: cursor })?
                    + 1;
                virtual_end = virtual_end
                    .checked_add(length)
                    .ok_or(WireTableError::BlockBounds { at: cursor })?;
                if virtual_end > virtual_size {
                    return Err(WireTableError::BlockBounds { at: cursor });
                }
                cursor += length;
            }
            WirePointer::Offset(p)
                if p.block as usize == XFILE_BLOCK_VIRTUAL
                    && p.offset as usize >= strings_size
                    && (p.offset as usize) < virtual_end => {}
            _ => return Err(WireTableError::InvalidCountPointer { at }),
        }
    }

    if asset_count > 0 {
        virtual_end = virtual_end
            .checked_add(3)
            .ok_or(WireTableError::BlockBounds { at: cursor })?
            & !3;
    }
    let string_data = &data[slots + strings_size..cursor];
    let entry_bytes = asset_count
        .checked_mul(2 * width)
        .ok_or(WireTableError::BlockBounds { at: cursor })?;
    if virtual_end
        .checked_add(entry_bytes)
        .is_none_or(|end| end > virtual_size)
    {
        return Err(WireTableError::BlockBounds { at: cursor });
    }
    let entries = bytes(data, cursor, entry_bytes)?;
    for i in 0..asset_count {
        let at = cursor + i * 2 * width;
        let raw = count(data, at)? as u32;
        if decode_type(raw).is_none() {
            return Err(WireTableError::UnknownAssetType { at, raw });
        }

        if raw == unchecked_asset_type {
            continue;
        }
        if let WirePointer::Offset(p) = pointer(data, at + width, format)?
            && p.offset as usize >= block_size(p.block as usize)?
        {
            return Err(WireTableError::BlockBounds { at: at + width });
        }
    }
    cursor += entry_bytes;

    if asset_count == 0 && cursor != data.len() {
        return Err(WireTableError::TrailingEmptyData { at: cursor });
    }
    Ok(SharedWireAssetTable {
        format,
        decode_type,
        string_count,
        asset_count,
        bodies_offset: cursor,
        entries,
        string_slots: &data[slots..slots + strings_size],
        string_data,
    })
}
