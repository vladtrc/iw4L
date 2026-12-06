//! Immutable, section-indexed cooked asset storage.
//!
//! The directory is sorted by stable section ID; payloads are aligned and
//! borrowed directly from a read-only mapping. Cache writers publish a new
//! inode atomically, so readers never observe partially written bundles.
use std::fs::File;
use std::io::{self, Write};
use std::ops::Range;

use memmap2::{Mmap, MmapOptions};

const MAGIC: &[u8; 8] = b"IWLBNDL1";
const HEADER: usize = 16;
const ENTRY: usize = 32;
const ALIGN: usize = 16;

#[derive(Debug)]
struct Section {
    id: u64,
    bytes: Range<usize>,
    hash: u64,
}

/// A read-only cache inode. All cache updates publish by atomic replacement.
#[derive(Clone, Debug)]
pub struct MappedCache(std::sync::Arc<Mmap>);

impl MappedCache {
    pub fn open(kind: &str, key: &str) -> Option<Self> {
        Self::from_file(&crate::cache_open(kind, key)?)
    }

    pub(crate) fn from_file(file: &File) -> Option<Self> {
        // SAFETY: the cache writer never edits/truncates a published inode.
        let map = unsafe { MmapOptions::new().map(file).ok()? };
        Some(Self(std::sync::Arc::new(map)))
    }
}

impl std::ops::Deref for MappedCache {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.0.as_ref()
    }
}

#[derive(Debug)]
pub struct CookedBundle {
    map: MappedCache,
    sections: Vec<Section>,
}

fn aligned(n: usize) -> Option<usize> {
    n.checked_add(ALIGN - 1).map(|v| v & !(ALIGN - 1))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(offset..offset.checked_add(4)?)?.try_into().ok()?))
}

fn read_u64(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(bytes.get(offset..offset.checked_add(8)?)?.try_into().ok()?))
}

fn directory(bytes: &[u8], version: u32) -> Option<Vec<Section>> {
    if bytes.get(..8)? != MAGIC || read_u32(bytes, 8)? != version {
        return None;
    }
    let count = read_u32(bytes, 12)? as usize;
    let end = HEADER.checked_add(count.checked_mul(ENTRY)?)?;
    bytes.get(..end)?;
    let mut previous_end = aligned(end)?;
    let mut previous_id = None;
    let mut sections = Vec::with_capacity(count);
    for i in 0..count {
        let at = HEADER + i * ENTRY;
        let id = read_u64(bytes, at)?;
        let start = usize::try_from(read_u64(bytes, at + 8)?).ok()?;
        let len = usize::try_from(read_u64(bytes, at + 16)?).ok()?;
        let hash = read_u64(bytes, at + 24)?;
        let end = start.checked_add(len)?;
        if previous_id.is_some_and(|previous| previous >= id)
            || start < previous_end || !start.is_multiple_of(ALIGN)
            || end > bytes.len()
        {
            return None;
        }
        sections.push(Section { id, bytes: start..end, hash });
        previous_id = Some(id);
        previous_end = end;
    }
    Some(sections)
}

impl CookedBundle {
    pub fn open_cached(kind: &str, key: &str, version: u32) -> Option<Self> {
        let file = crate::cache_open(kind, key)?;
        Self::map_immutable(&file, version)
    }

    fn map_immutable(file: &File, version: u32) -> Option<Self> {
        let map = MappedCache::from_file(file)?;
        let sections = directory(&map, version)?;
        Some(Self { map, sections })
    }

    pub fn section(&self, id: u64) -> Option<&[u8]> {
        let slot = self.sections.binary_search_by_key(&id, |section| section.id).ok()?;
        self.section_bytes(&self.sections[slot])
    }

    fn section_bytes(&self, section: &Section) -> Option<&[u8]> {
        let bytes = self.map.get(section.bytes.clone())?;
        (crate::fnv1a64(bytes) == section.hash).then_some(bytes)
    }

    pub fn sections(&self) -> impl Iterator<Item = (u64, &[u8])> {
        self.sections.iter().filter_map(|section| Some((section.id, self.section_bytes(section)?)))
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
    let invalid = || io::Error::new(io::ErrorKind::InvalidInput, "invalid cooked bundle directory");
    if sections.windows(2).any(|pair| pair[0].0 >= pair[1].0) {
        return Err(invalid());
    }
    let count = u32::try_from(sections.len()).map_err(|_| invalid())?;
    let directory_end = HEADER.checked_add(sections.len().checked_mul(ENTRY).ok_or_else(invalid)?).ok_or_else(invalid)?;
    let mut offset = aligned(directory_end).ok_or_else(invalid)?;
    out.write_all(MAGIC)?;
    out.write_all(&version.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    for &(id, bytes) in sections {
        out.write_all(&id.to_le_bytes())?;
        out.write_all(&(offset as u64).to_le_bytes())?;
        out.write_all(&(bytes.len() as u64).to_le_bytes())?;
        out.write_all(&crate::fnv1a64(bytes).to_le_bytes())?;
        offset = aligned(offset.checked_add(bytes.len()).ok_or_else(invalid)?).ok_or_else(invalid)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_rejects_overlaps_and_bad_version() {
        let mut bytes = Vec::new();
        write_bundle(&mut bytes, 7, &[(1, b"first"), (2, b"second")]).unwrap();
        let sections = directory(&bytes, 7).unwrap();
        assert_eq!(&bytes[sections[1].bytes.clone()], b"second");
        assert!(directory(&bytes, 8).is_none());
        let start = sections[0].bytes.start as u64;
        bytes[HEADER + ENTRY + 8..HEADER + ENTRY + 16].copy_from_slice(&start.to_le_bytes());
        assert!(directory(&bytes, 7).is_none());
    }

    #[test]
    fn mapped_rows_keep_the_inode_and_detach_on_write() {
        let path = std::env::temp_dir().join(format!("iwl-bundle-test-{}", std::process::id()));
        let rows = [1u32, 2, 3];
        {
            let mut file = File::create(&path).unwrap();
            write_bundle(&mut file, 1, &[(3, bytemuck::cast_slice(&rows))]).unwrap();
        }
        let bundle = std::sync::Arc::new(CookedBundle::map_immutable(&File::open(&path).unwrap(), 1).unwrap());
        let mut mapped = CookedRows::<u32>::from_section(bundle, 3).unwrap();
        let old = mapped.clone();
        mapped.push(4);
        assert_eq!(mapped.as_slice(), &[1, 2, 3, 4]);
        assert_eq!(old.as_slice(), &rows);
        drop(old);
        drop(mapped);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn duplicate_ids_and_truncated_payload_are_rejected() {
        assert!(write_bundle(&mut Vec::new(), 1, &[(3, b"x"), (3, b"y")]).is_err());
        let mut bytes = Vec::new();
        write_bundle(&mut bytes, 1, &[(3, b"abc")]).unwrap();
        bytes.pop();
        assert!(directory(&bytes, 1).is_none());
    }
}

/// Typed immutable rows backed by a cooked section or a freshly built vector.
/// Cloning shares the backing; mutation explicitly detaches it (atlas edits).
#[derive(Clone, Debug)]
enum RowBacking<T: bytemuck::Pod> {
    Owned(std::sync::Arc<Vec<T>>),
    Mapped {
        bundle: std::sync::Arc<CookedBundle>,
        bytes: Range<usize>,
        // The validated section is aligned and an integral number of rows.
        row: std::marker::PhantomData<T>,
    },
}

#[derive(Clone, Debug)]
pub struct CookedRows<T: bytemuck::Pod>(RowBacking<T>);

impl<T: bytemuck::Pod> Default for CookedRows<T> {
    fn default() -> Self { Vec::new().into() }
}

impl<T: bytemuck::Pod> From<Vec<T>> for CookedRows<T> {
    fn from(rows: Vec<T>) -> Self { Self(RowBacking::Owned(std::sync::Arc::new(rows))) }
}

impl<T: bytemuck::Pod> CookedRows<T> {
    pub fn from_section(bundle: std::sync::Arc<CookedBundle>, id: u64) -> Option<Self> {
        let slot = bundle.sections.binary_search_by_key(&id, |s| s.id).ok()?;
        let section = &bundle.sections[slot];
        bytemuck::try_cast_slice::<u8, T>(bundle.section_bytes(section)?).ok()?;
        let bytes = section.bytes.clone();
        Some(Self(RowBacking::Mapped { bundle, bytes, row: std::marker::PhantomData }))
    }

    pub fn as_slice(&self) -> &[T] {
        match &self.0 {
            RowBacking::Owned(rows) => rows,
            RowBacking::Mapped { bundle, bytes, .. } =>
                bytemuck::cast_slice(&bundle.map[bytes.clone()]),
        }
    }

    fn make_mut(&mut self) -> &mut Vec<T> {
        if let RowBacking::Mapped { .. } = self.0 {
            *self = self.as_slice().to_vec().into();
        }
        let RowBacking::Owned(rows) = &mut self.0 else { unreachable!() };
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
    fn deref(&self) -> &[T] { self.as_slice() }
}

impl<T: bytemuck::Pod> AsRef<[T]> for CookedRows<T> {
    fn as_ref(&self) -> &[T] { self.as_slice() }
}


impl<T: bytemuck::Pod> std::ops::DerefMut for CookedRows<T> {
    fn deref_mut(&mut self) -> &mut [T] { self.make_mut().as_mut_slice() }
}

impl<T: bytemuck::Pod> FromIterator<T> for CookedRows<T> {
    fn from_iter<I: IntoIterator<Item = T>>(iter: I) -> Self {
        iter.into_iter().collect::<Vec<_>>().into()
    }
}

impl<'a, T: bytemuck::Pod> IntoIterator for &'a CookedRows<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter { self.iter() }
}

impl<'a, T: bytemuck::Pod> IntoIterator for &'a mut CookedRows<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter { self.iter_mut() }
}
