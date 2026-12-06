//! Archive central-directory products: immutable names and entry metadata.
use super::{IwdFile, IwdIndex, IwdSoundIndex};
use crate::cooked_bundle::{CookedBundle, CookedRows};
use std::{path::Path, sync::Arc};

const IMAGE_KIND: &str = "iwd_image_index";
const SOUND_KIND: &str = "iwd_sound_index";
const VERSION: u32 = 1;
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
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
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SoundRow {
    name: [u32; 2],
    archive: [u32; 2],
    entry: [u32; 2],
}

fn key(kind: &str, directory: &Path, revision: u64) -> String {
    crate::cooked_vault::cooked_cas_key(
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
fn archive(directory: &Path, strings: &[u8], span: [u32; 2]) -> Option<std::path::PathBuf> {
    let name = get(strings, span)?;
    let path = Path::new(name);
    if path.file_name()?.to_str()? != name || !super::is_iwd_archive(path) {
        return None;
    }
    Some(directory.join(path))
}

pub(super) fn open_images(directory: &Path, revision: u64) -> Option<IwdIndex> {
    let bundle = Arc::new(CookedBundle::open_cached(
        IMAGE_KIND,
        &key(IMAGE_KIND, directory, revision),
        VERSION,
    )?);
    let rows = CookedRows::<ImageRow>::from_section(bundle.clone(), 1)?;
    let strings = bundle.section(2)?;
    let archives =
        usize::try_from(*CookedRows::<u64>::from_section(bundle.clone(), 3)?.first()?).ok()?;
    let mut index = IwdIndex {
        images: Default::default(),
        archives,
    };
    for row in rows.iter() {
        if row._pad != 0 {
            return None;
        }
        let name = get(strings, row.name)?.to_owned();
        let file = IwdFile {
            archive: archive(directory, strings, row.archive)?,
            entry: get(strings, row.entry)?.to_owned(),
            crc32: row.crc32,
            size: row.size,
            archive_revision: row.archive_revision,
            reader: None,
        };
        index.images.entry(name).or_default().push(file);
    }
    Some(index)
}
pub(super) fn store_images(directory: &Path, revision: u64, index: &IwdIndex) -> Option<()> {
    let mut names: Vec<_> = index.images.iter().collect();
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
    let archives = [index.archives as u64];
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

pub(super) fn open_sounds(directory: &Path, revision: u64) -> Option<IwdSoundIndex> {
    let bundle = Arc::new(CookedBundle::open_cached(
        SOUND_KIND,
        &key(SOUND_KIND, directory, revision),
        VERSION,
    )?);
    let rows = CookedRows::<SoundRow>::from_section(bundle.clone(), 1)?;
    let strings = bundle.section(2)?;
    let mut index = IwdSoundIndex {
        dir: directory.to_owned(),
        sounds: Default::default(),
    };
    for row in rows.iter() {
        let name = get(strings, row.name)?.to_owned();
        let value = (
            archive(directory, strings, row.archive)?,
            get(strings, row.entry)?.to_owned(),
        );
        if index.sounds.insert(name, value).is_some() {
            return None;
        }
    }
    Some(index)
}
pub(super) fn store_sounds(directory: &Path, revision: u64, index: &IwdSoundIndex) -> Option<()> {
    let mut names: Vec<_> = index.sounds.iter().collect();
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
