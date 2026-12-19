//! Immutable, section-indexed cooked asset storage.
//!
//! The directory is sorted by stable section ID; payloads are aligned and
//! borrowed directly from a read-only mapping. Cache writers publish a new
//! inode atomically, so readers never observe partially written bundles.
use std::fs::File;
use std::io::{self, Write};
use std::ops::Range;

use crate::ReferenceDomain;
use memmap2::{Mmap, MmapOptions};

const MAGIC: &[u8; 8] = b"IWLBNDL1";
const HEADER: usize = 16;
const ENTRY: usize = size_of::<SectionRow>();
const ALIGN: usize = 16;

/// Wire-format directory row. Byte arrays retain the little-endian ABI and
/// have alignment one even when a bundle is a view into a larger mapping.
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SectionRow {
    id: [u8; 8],
    start: [u8; 8],
    len: [u8; 8],
    hash: [u8; 8],
}

impl SectionRow {
    fn id(&self) -> u64 {
        u64::from_le_bytes(self.id)
    }

    fn range(&self) -> Option<Range<usize>> {
        let start = usize::try_from(u64::from_le_bytes(self.start)).ok()?;
        let len = usize::try_from(u64::from_le_bytes(self.len)).ok()?;
        Some(start..start.checked_add(len)?)
    }
}

/// Stable identity of a byte range within one immutable cooked product.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProductRange {
    pub kind: std::sync::Arc<str>,
    pub key: std::sync::Arc<str>,
    pub offset: u64,
    pub len: u64,
}

/// A checked reference to a product slice. The digest also binds a metadata
/// snapshot to the exact bytes it saw before a cache inode was republished.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProductReference {
    pub range: ProductRange,
    pub checksum: [u8; 32],
}

impl ProductReference {
    pub fn mapped(map: &MappedCache, domain: ReferenceDomain) -> Option<Self> {
        let origin = map.origin.as_ref()?;
        if map.is_empty() || !domain.allows(&origin.kind) {
            return None;
        }
        let range = map.record_range()?;
        Some(Self {
            range,
            checksum: *blake3::hash(map).as_bytes(),
        })
    }

    /// Generated rows/texels have no source product. Keep one immutable
    /// content-addressed payload per byte sequence.
    pub fn content_addressed(domain: ReferenceDomain, bytes: &[u8]) -> Result<Self, String> {
        let kind = domain.content_kind();
        if bytes.is_empty() {
            return Err("empty cooked payload must use no reference".into());
        }
        let hash = blake3::hash(bytes);
        let key = hash.to_hex().to_string();
        if crate::artifact_cache::writing_product(kind, &key) {
            return Err(format!("self-referential cooked product {kind}/{key}"));
        }
        if MappedCache::open(kind, &key)
            .is_none_or(|existing| existing.len() != bytes.len() || blake3::hash(&existing) != hash)
        {
            crate::cache_put(kind, &key, bytes)?;
        }
        Ok(Self {
            range: ProductRange {
                kind: std::sync::Arc::from(kind),
                key: std::sync::Arc::from(key),
                offset: 0,
                len: bytes.len() as u64,
            },
            checksum: *hash.as_bytes(),
        })
    }

    pub fn open(&self, domain: ReferenceDomain) -> Result<MappedCache, String> {
        let range = &self.range;
        if !domain.allows(&range.kind) || range.len == 0 {
            return Err("invalid cooked range product".into());
        }
        let start = usize::try_from(range.offset).map_err(|_| "cooked range offset overflow")?;
        let end = range
            .offset
            .checked_add(range.len)
            .and_then(|end| usize::try_from(end).ok())
            .ok_or("cooked range length overflow")?;
        let product = MappedCache::open_product(
            &range.kind,
            &range.key,
            crate::iwpack::ProductRead::Reference,
        )
        .ok_or("missing cooked range product")?;
        let mapped = product
            .view(start..end)
            .ok_or("cooked range outside product")?;
        if blake3::hash(&mapped).as_bytes() != &self.checksum {
            return Err("cooked range checksum mismatch".into());
        }
        Ok(mapped)
    }
}

#[derive(Debug)]
struct ProductOrigin {
    kind: std::sync::Arc<str>,
    key: std::sync::Arc<str>,
    start: usize,
    end: usize,
}

/// A read-only cache inode. All cache updates publish by atomic replacement.
/// Views retain the originating product and its relative range.
#[derive(Clone, Debug)]
pub struct MappedCache {
    map: std::sync::Arc<Mmap>,
    bytes: Range<usize>,
    origin: Option<std::sync::Arc<ProductOrigin>>,
}

impl MappedCache {
    pub fn open(kind: &str, key: &str) -> Option<Self> {
        Self::open_product(kind, key, crate::iwpack::ProductRead::Required)
    }

    /// Optional cooked outcome: an absent key is not a failed pack lookup.
    /// A selected pack remains the sole source, including for optional reads.
    pub fn open_optional(kind: &str, key: &str) -> Option<Self> {
        Self::open_product(kind, key, crate::iwpack::ProductRead::Optional)
    }

    fn open_product(kind: &str, key: &str, read: crate::iwpack::ProductRead) -> Option<Self> {
        use crate::iwpack::ProductSource;
        let mapped = match crate::iwpack::product_source(kind, key, read) {
            ProductSource::Pack(bytes) => bytes?,
            ProductSource::Loose => {
                let map = Self::from_file(&crate::artifact_cache::open_loose(kind, key)?)?;
                crate::iwpack::record_product_read(kind, key, &map);
                map
            }
        };
        Some(mapped.with_product(kind, key))
    }

    /// Resolve exclusively from the selected pack (no loose-cache fallback).
    pub fn open_selected(kind: &str, key: &str) -> Option<Self> {
        Some(crate::iwpack::selected_product(kind, key)?.with_product(kind, key))
    }

    fn with_product(mut self, kind: &str, key: &str) -> Self {
        self.origin = Some(std::sync::Arc::new(ProductOrigin {
            kind: std::sync::Arc::from(kind),
            key: std::sync::Arc::from(key),
            start: self.bytes.start,
            end: self.bytes.end,
        }));
        self
    }

    /// Publish this view's dependency when serializing a containing product.
    /// The range is relative to the product, not to the archive's mmap.
    fn record_range(&self) -> Option<ProductRange> {
        let origin = self.origin.as_ref()?;
        if crate::artifact_cache::writing_product(&origin.kind, &origin.key) {
            return None;
        }
        let offset = u64::try_from(self.bytes.start.checked_sub(origin.start)?).ok()?;
        let len = u64::try_from(self.bytes.len()).ok()?;
        if crate::iwpack::recording() {
            crate::iwpack::record_product_reference(
                &origin.kind,
                &origin.key,
                Self {
                    map: self.map.clone(),
                    bytes: origin.start..origin.end,
                    origin: self.origin.clone(),
                },
            );
        }
        Some(ProductRange {
            kind: origin.kind.clone(),
            key: origin.key.clone(),
            offset,
            len,
        })
    }

    /// Two immutable views may share the exact mapping or represent equal
    /// bytes from different published inodes.
    pub(crate) fn same_payload(&self, other: &Self) -> bool {
        (std::sync::Arc::ptr_eq(&self.map, &other.map) && self.bytes == other.bytes)
            || self[..] == other[..]
    }

    /// Map a published immutable file. Its inode must not be edited or
    /// truncated while mapped; writers replace the directory entry instead.
    pub fn open_path(path: &std::path::Path) -> Option<Self> {
        Self::from_file(&File::open(path).ok()?)
    }

    pub(crate) fn from_file(file: &File) -> Option<Self> {
        // SAFETY: the cache writer never edits/truncates a published inode.
        let map = unsafe { MmapOptions::new().map(file).ok()? };
        let bytes = 0..map.len();
        Some(Self {
            map: std::sync::Arc::new(map),
            bytes,
            origin: None,
        })
    }
    pub fn view(&self, bytes: Range<usize>) -> Option<Self> {
        if bytes.start > bytes.end || bytes.end > self.bytes.len() {
            return None;
        }
        Some(Self {
            map: self.map.clone(),
            bytes: self.bytes.start + bytes.start..self.bytes.start + bytes.end,
            origin: self.origin.clone(),
        })
    }
    pub fn release_clean_pages(&self) {
        self.release_clean_range(0..self.len());
    }

    pub(crate) fn release_clean_range(&self, bytes: Range<usize>) {
        #[cfg(unix)]
        if bytes.start < bytes.end && bytes.end <= self.bytes.len() {
            // SAFETY: this mapping is file-backed, read-only and its published
            // inode is immutable. Re-faulting the range yields identical bytes.
            let _ = unsafe {
                self.map.unchecked_advise_range(
                    memmap2::UncheckedAdvice::DontNeed,
                    self.bytes.start + bytes.start,
                    bytes.end - bytes.start,
                )
            };
        }
        #[cfg(not(unix))]
        let _ = bytes;
    }
}

impl std::ops::Deref for MappedCache {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.map[self.bytes.clone()]
    }
}

#[derive(Debug)]
pub struct CookedBundle {
    map: MappedCache,
    directory_end: usize,
}

fn aligned(n: usize) -> Option<usize> {
    n.checked_add(ALIGN - 1).map(|v| v & !(ALIGN - 1))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?,
    ))
}

impl CookedBundle {
    pub fn open_cached(kind: &str, key: &str, version: u32) -> Option<Self> {
        Self::from_mapping(MappedCache::open(kind, key)?, version)
    }

    fn from_mapping(map: MappedCache, version: u32) -> Option<Self> {
        if map.get(..8)? != MAGIC || read_u32(&map, 8)? != version {
            return None;
        }
        let count = usize::try_from(read_u32(&map, 12)?).ok()?;
        let directory_end = HEADER.checked_add(count.checked_mul(ENTRY)?)?;
        let rows =
            bytemuck::try_cast_slice::<u8, SectionRow>(map.get(HEADER..directory_end)?).ok()?;
        let mut previous_end = aligned(directory_end)?;
        let mut previous_id = None;
        for row in rows {
            let range = row.range()?;
            if previous_id.is_some_and(|previous| previous >= row.id())
                || range.start < previous_end
                || !range.start.is_multiple_of(ALIGN)
                || range.end > map.len()
            {
                return None;
            }
            previous_id = Some(row.id());
            previous_end = range.end;
        }
        Some(Self { map, directory_end })
    }

    fn rows(&self) -> &[SectionRow] {
        // The complete directory was validated before the immutable mapping
        // could be exposed. No decoded directory allocation is needed.
        bytemuck::cast_slice(&self.map[HEADER..self.directory_end])
    }

    fn find(&self, id: u64) -> Option<&SectionRow> {
        let rows = self.rows();
        let slot = rows.binary_search_by_key(&id, SectionRow::id).ok()?;
        rows.get(slot)
    }

    fn admitted_range(&self, row: &SectionRow) -> Option<Range<usize>> {
        let range = row.range()?;
        let bytes = self.map.get(range.clone())?;
        (crate::fnv1a64(bytes) == u64::from_le_bytes(row.hash)).then_some(range)
    }

    pub fn section(&self, id: u64) -> Option<&[u8]> {
        self.map.get(self.admitted_range(self.find(id)?)?)
    }

    fn mapped_section(&self, id: u64) -> Option<MappedCache> {
        self.map.view(self.admitted_range(self.find(id)?)?)
    }

    pub fn sections(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.rows()
            .iter()
            .filter_map(|row| Some((row.id(), self.map.get(self.admitted_range(row)?)?)))
    }

    pub fn write_cached<'a>(
        kind: &str,
        key: &str,
        version: u32,
        sections: impl IntoIterator<Item = (u64, &'a [u8])>,
    ) -> Result<(), String> {
        let mut sections: Vec<_> = sections.into_iter().collect();
        sections.sort_unstable_by_key(|(id, _)| *id);
        crate::cache_put_with(kind, key, |file| write_bundle(file, version, &sections))
    }
}

fn write_bundle(out: &mut impl Write, version: u32, sections: &[(u64, &[u8])]) -> io::Result<()> {
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid cooked bundle directory",
        )
    };
    if sections.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
        return Err(invalid());
    }
    let count = u32::try_from(sections.len()).map_err(|_| invalid())?;
    let directory_end = HEADER
        .checked_add(sections.len().checked_mul(ENTRY).ok_or_else(invalid)?)
        .ok_or_else(invalid)?;
    let mut offset = aligned(directory_end).ok_or_else(invalid)?;
    out.write_all(MAGIC)?;
    out.write_all(&version.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    for &(id, bytes) in sections {
        let row = SectionRow {
            id: id.to_le_bytes(),
            start: (offset as u64).to_le_bytes(),
            len: (bytes.len() as u64).to_le_bytes(),
            hash: crate::fnv1a64(bytes).to_le_bytes(),
        };
        out.write_all(bytemuck::bytes_of(&row))?;
        offset =
            aligned(offset.checked_add(bytes.len()).ok_or_else(invalid)?).ok_or_else(invalid)?;
    }
    let mut cursor = directory_end;
    for &(_, bytes) in sections {
        let next = aligned(cursor).ok_or_else(invalid)?;
        out.write_all(&[0; ALIGN][..next - cursor])?;
        out.write_all(bytes)?;
        cursor = next.checked_add(bytes.len()).ok_or_else(invalid)?;
    }
    Ok(())
}

/// Typed immutable rows backed by a cooked section or a freshly built vector.
/// Cloning shares the backing; mutation explicitly detaches it (atlas edits).
#[derive(Clone, Debug)]
enum RowBacking<T: bytemuck::Pod> {
    Owned(std::sync::Arc<Vec<T>>),
    Mapped(MappedCache, std::marker::PhantomData<T>),
}

#[derive(Clone, Debug)]
pub struct CookedRows<T: bytemuck::Pod>(RowBacking<T>);

impl<T: bytemuck::Pod> Default for CookedRows<T> {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl<T: bytemuck::Pod> From<Vec<T>> for CookedRows<T> {
    fn from(rows: Vec<T>) -> Self {
        Self(RowBacking::Owned(std::sync::Arc::new(rows)))
    }
}

impl<T: bytemuck::Pod> CookedRows<T> {
    pub fn from_section(bundle: &CookedBundle, id: u64) -> Option<Self> {
        let mapped = bundle.mapped_section(id)?;
        bytemuck::try_cast_slice::<u8, T>(&mapped).ok()?;
        Some(Self(RowBacking::Mapped(mapped, std::marker::PhantomData)))
    }

    pub fn mapped(&self) -> Option<&MappedCache> {
        match &self.0 {
            RowBacking::Mapped(mapped, _) => Some(mapped),
            RowBacking::Owned(_) => None,
        }
    }

    pub fn as_slice(&self) -> &[T] {
        match &self.0 {
            RowBacking::Owned(rows) => rows,
            RowBacking::Mapped(mapped, _) => bytemuck::cast_slice(mapped),
        }
    }

    fn make_mut(&mut self) -> &mut Vec<T> {
        if let RowBacking::Mapped(..) = self.0 {
            *self = self.as_slice().to_vec().into();
        }
        let RowBacking::Owned(rows) = &mut self.0 else {
            unreachable!()
        };
        std::sync::Arc::make_mut(rows)
    }

    pub fn reserve(&mut self, additional: usize) {
        self.make_mut().reserve(additional);
    }

    pub fn push(&mut self, value: T) {
        self.make_mut().push(value);
    }

    pub fn extend_from_slice(&mut self, values: &[T]) {
        self.make_mut().extend_from_slice(values);
    }

    pub fn extend(&mut self, values: impl IntoIterator<Item = T>) {
        self.make_mut().extend(values);
    }
}

impl<T: bytemuck::Pod> std::ops::Deref for CookedRows<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: bytemuck::Pod> AsRef<[T]> for CookedRows<T> {
    fn as_ref(&self) -> &[T] {
        self.as_slice()
    }
}

impl<T: bytemuck::Pod> std::ops::DerefMut for CookedRows<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        self.make_mut().as_mut_slice()
    }
}

impl<T: bytemuck::Pod> FromIterator<T> for CookedRows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        iter.into_iter().collect::<Vec<_>>().into()
    }
}

impl<'a, T: bytemuck::Pod> IntoIterator for &'a CookedRows<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T: bytemuck::Pod> IntoIterator for &'a mut CookedRows<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T: bytemuck::Pod + PartialEq> PartialEq for CookedRows<T> {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}
impl<T: bytemuck::Pod + Eq> Eq for CookedRows<T> {}

pub struct BorrowedCookedRows<'a, T: bytemuck::Pod>(pub &'a [T]);

impl<T: bytemuck::Pod> serde::Serialize for BorrowedCookedRows<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let bytes: &[u8] = bytemuck::cast_slice(self.0);
        let reference = if bytes.is_empty() {
            None
        } else {
            Some(
                ProductReference::content_addressed(ReferenceDomain::Rows, bytes)
                    .map_err(serde::ser::Error::custom)?,
            )
        };
        serde::Serialize::serialize(&reference, serializer)
    }
}
impl<T: bytemuck::Pod> serde::Serialize for CookedRows<T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if let Some(reference) = self
            .mapped()
            .and_then(|map| ProductReference::mapped(map, ReferenceDomain::Rows))
        {
            return serde::Serialize::serialize(&Some(reference), serializer);
        }
        serde::Serialize::serialize(&BorrowedCookedRows(self.as_slice()), serializer)
    }
}
impl<'de, T: bytemuck::Pod> serde::Deserialize<'de> for CookedRows<T> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let Some(reference) =
            <Option<ProductReference> as serde::Deserialize>::deserialize(deserializer)?
        else {
            return Ok(Self::default());
        };
        let mapped = reference
            .open(ReferenceDomain::Rows)
            .map_err(serde::de::Error::custom)?;
        bytemuck::try_cast_slice::<u8, T>(&mapped).map_err(serde::de::Error::custom)?;
        Ok(Self(RowBacking::Mapped(mapped, std::marker::PhantomData)))
    }
}
