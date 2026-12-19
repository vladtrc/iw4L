//! Cooker-owned source inventory and its immutable, indexed runtime view.
use crate::cooked_bundle::MappedCache;
use bincode::Options;
use bytemuck::{Pod, Zeroable};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, mem::size_of, path::PathBuf};

pub(super) const KEY: &str = "v2";
const MAGIC: [u8; 8] = *b"IWSRC002";
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum SourceTag {
    File = 0,
    Installation = 1,
    Entry = 2,
    Directory = 3,
    Roots = 4,
}

impl SourceTag {
    fn parse(tag: u8) -> Option<Self> {
        Some(match tag {
            0 => Self::File,
            1 => Self::Installation,
            2 => Self::Entry,
            3 => Self::Directory,
            4 => Self::Roots,
            _ => return None,
        })
    }

    fn is_revision(self) -> bool {
        matches!(self, Self::File | Self::Installation)
    }
}
#[derive(Clone, Copy)]
pub(crate) enum SourceKind {
    File,
    Installation,
}

impl SourceKind {
    fn tag(self) -> SourceTag {
        match self {
            Self::File => SourceTag::File,
            Self::Installation => SourceTag::Installation,
        }
    }
}

type PathId = [u8; 32];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SourceEntry {
    pub canonical: PathBuf,
    pub is_file: bool,
    pub is_dir: bool,
}

pub(super) type SourceDirectory = Result<Vec<Result<PathBuf, String>>, String>;

/// All observations use the same canonical key space, also used by the
/// on-disk directory. Values remain typed until serialization.
#[derive(Debug, PartialEq, Eq)]
enum SourceValue {
    Revision(u64),
    Entry(Result<SourceEntry, String>),
    Directory(SourceDirectory),
    Roots(Vec<PathBuf>),
}

impl SourceValue {
    fn encode(&self) -> Result<Vec<u8>, String> {
        match self {
            Self::Revision(value) => Ok(value.to_le_bytes().to_vec()),
            Self::Entry(value) => encode_value(value),
            Self::Directory(value) => encode_value(value),
            Self::Roots(value) => encode_value(value),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct SourceManifest {
    records: BTreeMap<(SourceTag, PathId), SourceValue>,
    changed: bool,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Header {
    magic: [u8; 8],
    count: [u8; 8],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Row {
    tag: u8,
    reserved: [u8; 7],
    key: PathId,
    start: [u8; 8],
    len: [u8; 8],
}

fn encode_value<T: Serialize>(value: &T) -> Result<Vec<u8>, String> {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .serialize(value)
        .map_err(|e| format!("encode source inventory value: {e}"))
}

fn decode_value<T: DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(bytes.len() as u64)
        .reject_trailing_bytes()
        .deserialize(bytes)
        .ok()
}

fn number(value: [u8; 8]) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(value)).ok()
}

impl SourceManifest {
    fn observe(&mut self, tag: SourceTag, key: PathId, value: SourceValue) {
        let mutable_roots = tag == SourceTag::Roots;
        match self.records.entry((tag, key)) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(value);
            }
            std::collections::btree_map::Entry::Occupied(mut entry) => {
                if mutable_roots {
                    // Configured roots may be initialized after startup.
                    entry.insert(value);
                } else {
                    self.changed |= *entry.get() != value;
                }
            }
        }
    }

    pub fn observe_revision(&mut self, kind: SourceKind, key: PathId, value: u64) {
        self.observe(kind.tag(), key, SourceValue::Revision(value));
    }

    pub fn observe_entry(&mut self, key: PathId, value: Result<SourceEntry, String>) {
        self.observe(SourceTag::Entry, key, SourceValue::Entry(value));
    }

    pub fn observe_directory(&mut self, key: PathId, value: SourceDirectory) {
        self.observe(SourceTag::Directory, key, SourceValue::Directory(value));
    }

    pub fn observe_roots(&mut self, key: PathId, value: Vec<PathBuf>) {
        self.observe(SourceTag::Roots, key, SourceValue::Roots(value));
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        if self.changed {
            return Err("source inventory or revision changed during pack recording".into());
        }
        let records = self
            .records
            .iter()
            .map(|(&(tag, key), value)| Ok((tag, key, value.encode()?)))
            .collect::<Result<Vec<_>, String>>()?;
        let header = Header {
            magic: MAGIC,
            count: (records.len() as u64).to_le_bytes(),
        };
        let mut offset = size_of::<Row>()
            .checked_mul(records.len())
            .and_then(|n| n.checked_add(size_of::<Header>()))
            .ok_or("source manifest directory too large")?;
        let mut rows = Vec::with_capacity(records.len());
        for (tag, key, value) in &records {
            rows.push(Row {
                tag: *tag as u8,
                reserved: [0; 7],
                key: *key,
                start: (offset as u64).to_le_bytes(),
                len: (value.len() as u64).to_le_bytes(),
            });
            offset = offset
                .checked_add(value.len())
                .ok_or("source manifest too large")?;
        }
        let mut bytes = Vec::with_capacity(offset);
        bytes.extend_from_slice(bytemuck::bytes_of(&header));
        bytes.extend_from_slice(bytemuck::cast_slice(&rows));
        for (_, _, value) in records {
            bytes.extend_from_slice(&value);
        }
        Ok(bytes)
    }
}

/// Retain the mapped product and borrow its fixed-width directory. Discovery
/// decodes only an individual variable-width path result on demand.
#[derive(Debug)]
pub(super) struct ManifestView {
    map: MappedCache,
    directory_end: usize,
}

impl ManifestView {
    pub fn open(map: MappedCache) -> Option<Self> {
        let header: &Header = bytemuck::try_from_bytes(map.get(..size_of::<Header>())?).ok()?;
        if header.magic != MAGIC {
            return None;
        }
        let directory_end = size_of::<Row>()
            .checked_mul(number(header.count)?)?
            .checked_add(size_of::<Header>())?;
        map.get(..directory_end)?;
        let view = Self { map, directory_end };
        let mut cursor = directory_end;
        let mut previous = None;
        for row in view.rows() {
            let identity = (row.tag, row.key);
            let len = number(row.len)?;
            let tag = SourceTag::parse(row.tag)?;
            if row.reserved != [0; 7]
                || previous.is_some_and(|key| key >= identity)
                || number(row.start)? != cursor
                || (tag.is_revision() && len != 8)
            {
                return None;
            }
            cursor = cursor.checked_add(len)?;
            view.map.get(..cursor)?;
            previous = Some(identity);
        }
        (cursor == view.map.len()).then_some(view)
    }

    fn rows(&self) -> &[Row] {
        bytemuck::cast_slice(&self.map[size_of::<Header>()..self.directory_end])
    }

    fn value(&self, tag: SourceTag, key: PathId) -> Option<&[u8]> {
        let rows = self.rows();
        let index = rows
            .binary_search_by_key(&(tag as u8, key), |row| (row.tag, row.key))
            .ok()?;
        let row = &rows[index];
        let start = number(row.start)?;
        self.map.get(start..start.checked_add(number(row.len)?)?)
    }

    pub fn revision(&self, kind: SourceKind, key: PathId) -> Option<u64> {
        Some(u64::from_le_bytes(
            self.value(kind.tag(), key)?.try_into().ok()?,
        ))
    }

    pub fn entry(&self, key: PathId) -> Option<Result<SourceEntry, String>> {
        decode_value(self.value(SourceTag::Entry, key)?)
    }

    pub fn directory(&self, key: PathId) -> Option<SourceDirectory> {
        decode_value(self.value(SourceTag::Directory, key)?)
    }

    pub fn roots(&self, key: PathId) -> Option<Vec<PathBuf>> {
        decode_value(self.value(SourceTag::Roots, key)?)
    }

    /// Offline verification checks every leaf in addition to the directory.
    pub fn verify_all(&self) -> bool {
        self.rows().iter().all(|row| {
            let Some(tag) = SourceTag::parse(row.tag) else {
                return false;
            };
            let Some(start) = number(row.start) else {
                return false;
            };
            let Some(end) = number(row.len).and_then(|len| start.checked_add(len)) else {
                return false;
            };
            let Some(bytes) = self.map.get(start..end) else {
                return false;
            };
            match tag {
                SourceTag::File | SourceTag::Installation => bytes.len() == 8,
                SourceTag::Entry => decode_value::<Result<SourceEntry, String>>(bytes).is_some(),
                SourceTag::Directory => decode_value::<SourceDirectory>(bytes).is_some(),
                SourceTag::Roots => decode_value::<Vec<PathBuf>>(bytes).is_some(),
            }
        })
    }
}
