//! Archive central-directory products: immutable names and entry metadata.
use super::{ImageIndexStorage, IwdFile, IwdIndex, IwdSoundIndex, SoundIndexStorage};
use crate::cooked_bundle::{CookedBundle, CookedRows};
use std::path::Path;

const IMAGE_KIND: &str = "iwd_image_index";
const SOUND_KIND: &str = "iwd_sound_index";
const VERSION: u32 = 1;
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ImageRow {
    name: [u32; 2],
    archive: [u32; 2],
    entry: [u32; 2],
    crc32: u32,
    _pad: u32,
    size: u64,
    archive_revision: u64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SoundRow {
    name: [u32; 2],
    archive: [u32; 2],
    entry: [u32; 2],
}

fn key(kind: &str, directory: &Path, revision: u64) -> String {
    crate::artifact_cache::cooked_key(
        kind,
        &[
            directory.to_string_lossy().as_bytes(),
            &revision.to_le_bytes(),
        ],
    )
}
fn put(strings: &mut Vec<u8>, text: &str) -> Option<[u32; 2]> {
    let span = [
        u32::try_from(strings.len()).ok()?,
        u32::try_from(text.len()).ok()?,
    ];
    strings.extend_from_slice(text.as_bytes());
    Some(span)
}
fn get(strings: &[u8], [start, len]: [u32; 2]) -> Option<&str> {
    let start = start as usize;
    std::str::from_utf8(strings.get(start..start.checked_add(len as usize)?)?).ok()
}
fn archive_name(strings: &[u8], span: [u32; 2]) -> Option<&str> {
    let name = get(strings, span)?;
    let path = Path::new(name);
    (path.file_name()?.to_str()? == name && super::is_iwd_archive(path)).then_some(name)
}

/// Ordered candidates remain rows within a single immutable mapped index.
#[derive(Debug)]
pub(super) struct CookedImageIndex {
    directory: std::path::PathBuf,
    rows: CookedRows<ImageRow>,
    strings: CookedRows<u8>,
}

impl CookedImageIndex {
    pub(super) fn candidates(&self, name: &str) -> Option<ImageCandidates<'_>> {
        let compare = |row: &ImageRow| {
            get(&self.strings, row.name)
                .expect("validated image name")
                .cmp(name)
        };
        let start = self.rows.partition_point(|row| compare(row).is_lt());
        let end = self.rows.partition_point(|row| !compare(row).is_gt());
        (start < end).then(|| ImageCandidates {
            directory: &self.directory,
            strings: &self.strings,
            rows: self.rows[start..end].iter(),
        })
    }
}

pub(super) struct ImageCandidates<'a> {
    directory: &'a Path,
    strings: &'a [u8],
    rows: std::slice::Iter<'a, ImageRow>,
}

impl Iterator for ImageCandidates<'_> {
    type Item = IwdFile;
    fn next(&mut self) -> Option<IwdFile> {
        let row = self.rows.next()?;
        Some(IwdFile {
            archive: self
                .directory
                .join(archive_name(self.strings, row.archive)?),
            entry: get(self.strings, row.entry)?.to_owned(),
            crc32: row.crc32,
            size: row.size,
            archive_revision: row.archive_revision,
        })
    }
}

pub(super) fn open_images(directory: &Path, revision: u64) -> Option<IwdIndex> {
    let bundle =
        CookedBundle::open_cached(IMAGE_KIND, &key(IMAGE_KIND, directory, revision), VERSION)?;
    let rows = CookedRows::<ImageRow>::from_section(&bundle, 1)?;
    let strings = CookedRows::<u8>::from_section(&bundle, 2)?;
    let archive_rows = CookedRows::<u64>::from_section(&bundle, 3)?;
    if archive_rows.len() != 1 {
        return None;
    }
    let archives = usize::try_from(archive_rows[0]).ok()?;
    let mut previous = None;
    for row in rows.iter() {
        let name = get(&strings, row.name)?;
        if row._pad != 0 || name.is_empty() || previous.is_some_and(|prev| prev > name) {
            return None;
        }
        previous = Some(name);
        archive_name(&strings, row.archive)?;
        if get(&strings, row.entry)?.is_empty() {
            return None;
        }
    }
    Some(IwdIndex {
        images: ImageIndexStorage::Cooked(CookedImageIndex {
            directory: directory.to_owned(),
            rows,
            strings,
        }),
        archives,
    })
}
pub(super) fn store_images(
    directory: &Path,
    revision: u64,
    images: &std::collections::HashMap<String, Vec<IwdFile>>,
    archive_count: usize,
) -> Option<()> {
    let mut names: Vec<_> = images.iter().collect();
    names.sort_unstable_by_key(|(name, _)| *name);
    let mut rows = Vec::new();
    let mut strings = Vec::new();
    for (name, files) in names {
        let name = put(&mut strings, name)?;
        for file in files {
            rows.push(ImageRow {
                name,
                archive: put(&mut strings, file.archive.file_name()?.to_str()?)?,
                entry: put(&mut strings, &file.entry)?,
                crc32: file.crc32,
                _pad: 0,
                size: file.size,
                archive_revision: file.archive_revision,
            });
        }
    }
    let archives = [archive_count as u64];
    CookedBundle::write_cached(
        IMAGE_KIND,
        &key(IMAGE_KIND, directory, revision),
        VERSION,
        [
            (1, bytemuck::cast_slice(&rows)),
            (2, &strings),
            (3, bytemuck::cast_slice(&archives)),
        ],
    )
    .ok()
}

/// Immutable sorted sound directory. Validate spans and ordering once and
/// keep the row/string sections mapped instead of cloning every path.
#[derive(Clone, Debug)]
pub(super) struct CookedSoundIndex {
    rows: CookedRows<SoundRow>,
    strings: CookedRows<u8>,
}

impl CookedSoundIndex {
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }

    pub(super) fn lookup(&self, name: &str) -> Option<(&str, &str)> {
        let index = self
            .rows
            .binary_search_by(|row| {
                get(&self.strings, row.name)
                    .expect("validated sound name")
                    .cmp(name)
            })
            .ok()?;
        let row = &self.rows[index];
        Some((
            get(&self.strings, row.archive)?,
            get(&self.strings, row.entry)?,
        ))
    }
}

pub(super) fn open_sounds(directory: &Path, revision: u64) -> Option<IwdSoundIndex> {
    let bundle =
        CookedBundle::open_cached(SOUND_KIND, &key(SOUND_KIND, directory, revision), VERSION)?;
    let rows = CookedRows::<SoundRow>::from_section(&bundle, 1)?;
    let strings = CookedRows::<u8>::from_section(&bundle, 2)?;
    let mut previous = None;
    for row in rows.iter() {
        let name = get(&strings, row.name)?;
        if name.is_empty() || previous.is_some_and(|prev| prev >= name) {
            return None;
        }
        previous = Some(name);
        archive_name(&strings, row.archive)?;
        if get(&strings, row.entry)?.is_empty() {
            return None;
        }
    }
    Some(IwdSoundIndex {
        dir: directory.to_owned(),
        sounds: SoundIndexStorage::Cooked(CookedSoundIndex { rows, strings }),
    })
}
pub(super) fn store_sounds(
    directory: &Path,
    revision: u64,
    sounds: &std::collections::HashMap<String, (std::path::PathBuf, String)>,
) -> Option<()> {
    let mut names: Vec<_> = sounds.iter().collect();
    names.sort_unstable_by_key(|(name, _)| *name);
    let mut rows = Vec::new();
    let mut strings = Vec::new();
    for (name, (archive, entry)) in names {
        rows.push(SoundRow {
            name: put(&mut strings, name)?,
            archive: put(&mut strings, archive.file_name()?.to_str()?)?,
            entry: put(&mut strings, entry)?,
        });
    }
    CookedBundle::write_cached(
        SOUND_KIND,
        &key(SOUND_KIND, directory, revision),
        VERSION,
        [(1, bytemuck::cast_slice(&rows)), (2, &strings)],
    )
    .ok()
}
