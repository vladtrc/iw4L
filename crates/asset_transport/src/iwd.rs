mod cooked;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Clone, Debug)]
pub struct IwdFile {
    archive: PathBuf,
    entry: String,
    crc32: u32,
    size: u64,
    archive_revision: u64,
}

impl IwdFile {
    pub fn entry(&self) -> &str {
        &self.entry
    }

    pub fn crc32(&self) -> u32 {
        self.crc32
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    /// Cooker-only source bytes. Packed image consumers read decoded mips or
    /// cubemap products, never a redundant IWI entry from the map pack.
    pub fn read_source(&self, limit: Option<usize>) -> Result<Vec<u8>, String> {
        read_archive_entry(
            &self.archive,
            &self.entry,
            self.archive_revision,
            Some((self.crc32, self.size)),
            limit,
        )
    }
}

#[derive(Debug, Default)]
pub struct IwdIndex {
    images: ImageIndexStorage,
    archives: usize,
}

#[derive(Debug)]
enum ImageIndexStorage {
    Source(HashMap<String, Vec<IwdFile>>),
    Cooked(cooked::CookedImageIndex),
}

impl Default for ImageIndexStorage {
    fn default() -> Self {
        Self::Source(HashMap::new())
    }
}

pub struct IwdImageCandidates<'a>(ImageCandidatesBacking<'a>);

enum ImageCandidatesBacking<'a> {
    Source(std::slice::Iter<'a, IwdFile>),
    Cooked(cooked::ImageCandidates<'a>),
}

impl<'a> Iterator for IwdImageCandidates<'a> {
    type Item = std::borrow::Cow<'a, IwdFile>;
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            ImageCandidatesBacking::Source(rows) => rows.next().map(std::borrow::Cow::Borrowed),
            ImageCandidatesBacking::Cooked(rows) => rows.next().map(std::borrow::Cow::Owned),
        }
    }
}

type IndexKey = (PathBuf, u64, u64);

type IndexBuild = Arc<OnceLock<Result<Arc<IwdIndex>, String>>>;

fn index_cache() -> &'static Mutex<HashMap<IndexKey, IndexBuild>> {
    static CACHE: OnceLock<Mutex<HashMap<IndexKey, IndexBuild>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

impl IwdIndex {
    pub fn open(directory: &Path) -> Result<Arc<Self>, String> {
        let key = (
            directory.to_path_buf(),
            installation_revision(directory),
            crate::iwpack::selection_id(),
        );
        let slot = {
            let mut cache = index_cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            cache.retain(|existing, _| existing.0 != key.0 || existing == &key);
            Arc::clone(cache.entry(key.clone()).or_default())
        };
        let built = slot
            .get_or_init(|| {
                if let Some(index) = cooked::open_images(directory, key.1) {
                    return Ok(Arc::new(index));
                }
                if crate::iwpack::selected_pack_active() {
                    return Err(format!(
                        "selected iwpack is missing image index for {}",
                        directory.display()
                    ));
                }
                let index = Self::open_uncached(directory)?;
                let ImageIndexStorage::Source(images) = &index.images else {
                    unreachable!("native index")
                };
                if cooked::store_images(directory, key.1, images, index.archives).is_some()
                    && let Some(mapped) = cooked::open_images(directory, key.1)
                {
                    return Ok(Arc::new(mapped));
                }
                if crate::iwpack::recording() {
                    return Err(format!(
                        "could not publish image index for {}",
                        directory.display()
                    ));
                }
                Ok(Arc::new(index))
            })
            .clone();
        if built.is_err() {
            let mut cache = index_cache()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if cache.get(&key).is_some_and(|live| Arc::ptr_eq(live, &slot)) {
                cache.remove(&key);
            }
        }
        built
    }

    pub fn is_cached(directory: &Path) -> bool {
        index_cache()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(
                directory.to_path_buf(),
                installation_revision(directory),
                crate::iwpack::selection_id(),
            ))
            .and_then(|build| build.get())
            .is_some_and(Result::is_ok)
    }

    pub fn archive_count(&self) -> usize {
        self.archives
    }

    pub fn image_candidates(&self, name: &str) -> Option<IwdImageCandidates<'_>> {
        let name = name.to_ascii_lowercase();
        let candidates = match &self.images {
            ImageIndexStorage::Source(images) => {
                ImageCandidatesBacking::Source(images.get(&name)?.iter())
            }
            ImageIndexStorage::Cooked(images) => {
                ImageCandidatesBacking::Cooked(images.candidates(&name)?)
            }
        };
        Some(IwdImageCandidates(candidates))
    }

    fn open_uncached(directory: &Path) -> Result<Self, String> {
        let mut archives = std::fs::read_dir(directory)
            .map_err(|error| format!("cannot read IWD directory {}: {error}", directory.display()))?
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| is_iwd_archive(path))
            .collect::<Vec<_>>();
        archives.sort();

        type IndexedArchive = (usize, Result<Vec<(String, IwdFile)>, String>);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done: Mutex<Vec<IndexedArchive>> = Mutex::new(Vec::with_capacity(archives.len()));
        let lanes = archives.len().min(index_lane_width());
        std::thread::scope(|scope| {
            for _ in 0..lanes {
                scope.spawn(|| {
                    loop {
                        let slot = next.fetch_add(1, Ordering::Relaxed);
                        let Some(path) = archives.get(slot) else {
                            return;
                        };
                        let indexed = index_image_entries(path);
                        done.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .push((slot, indexed));
                    }
                });
            }
        });
        let mut done = done
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        done.sort_by_key(|(slot, _)| *slot);
        let per_archive = done
            .into_iter()
            .map(|(_, indexed)| indexed)
            .collect::<Result<Vec<_>, String>>()?;

        let mut images: HashMap<String, Vec<IwdFile>> = HashMap::new();
        for entries in per_archive {
            for (name, file) in entries {
                images.entry(name).or_default().push(file);
            }
        }
        Ok(Self {
            images: ImageIndexStorage::Source(images),
            archives: archives.len(),
        })
    }
}

/// macOS writes an AppleDouble `._<name>` beside every file it copies onto
/// exFAT, FAT or a network share. `._iw_00.iwd` is not a zip, and one of them
/// in `main/` would fail the whole index.
fn is_iwd_archive(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("iwd"))
        && !path
            .file_name()
            .is_some_and(|name| name.as_encoded_bytes().starts_with(b"._"))
}

fn index_image_entries(path: &Path) -> Result<Vec<(String, IwdFile)>, String> {
    let archive_revision = file_revision(path);
    let mut lease = ArchiveLease::take(path, archive_revision)?;
    let archive = lease.archive_mut();
    let mut entries = Vec::new();
    for entry_index in 0..archive.len() {
        let entry = archive
            .by_index(entry_index)
            .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
        let exact = entry.name().to_owned();
        let normalized = exact.replace('\\', "/");
        let Some(name) = normalized
            .strip_prefix("images/")
            .and_then(|name| name.strip_suffix(".iwi"))
        else {
            continue;
        };
        if name.is_empty() || name.contains('/') {
            continue;
        }
        entries.push((
            name.to_ascii_lowercase(),
            IwdFile {
                archive: path.to_path_buf(),
                entry: exact,
                crc32: entry.crc32(),
                size: entry.size(),
                archive_revision,
            },
        ));
    }
    Ok(entries)
}

type OpenArchive = zip::ZipArchive<std::io::BufReader<std::fs::File>>;

type ArchiveKey = (PathBuf, u64);

static PARKED: OnceLock<Mutex<HashMap<ArchiveKey, Vec<OpenArchive>>>> = OnceLock::new();

const PARKED_LIMIT: usize = 256;

static PARKED_N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn index_lane_width() -> usize {
    static WIDTH: OnceLock<usize> = OnceLock::new();
    *WIDTH.get_or_init(|| {
        std::env::var("IW4L_IWD_INDEX_LANES")
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .filter(|lanes| *lanes > 0)
            .unwrap_or(4)
    })
}

fn parked() -> &'static Mutex<HashMap<ArchiveKey, Vec<OpenArchive>>> {
    PARKED.get_or_init(|| Mutex::new(HashMap::new()))
}

struct ArchiveLease {
    key: ArchiveKey,
    archive: Option<OpenArchive>,
}

impl ArchiveLease {
    fn take(path: &Path, revision: u64) -> Result<Self, String> {
        crate::iwpack::note_raw_archive()?;
        let key = (path.to_path_buf(), revision);
        let parked = {
            let mut readers = parked()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let archive = readers.get_mut(&key).and_then(Vec::pop);
            if archive.is_some() {
                PARKED_N.fetch_sub(1, Ordering::Relaxed);
            }
            if readers.get(&key).is_some_and(Vec::is_empty) {
                readers.remove(&key);
            }
            archive
        };
        let archive = if let Some(archive) = parked {
            archive
        } else {
            let disk = std::fs::File::open(path)
                .map_err(|error| format!("cannot open {}: {error}", path.display()))?;
            zip::ZipArchive::new(std::io::BufReader::new(disk))
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?
        };
        Ok(Self {
            key,
            archive: Some(archive),
        })
    }

    fn archive_mut(&mut self) -> &mut OpenArchive {
        self.archive
            .as_mut()
            .expect("lease holds its reader until drop")
    }
}

impl Drop for ArchiveLease {
    fn drop(&mut self) {
        let Some(archive) = self.archive.take() else {
            return;
        };

        if PARKED_N.fetch_add(1, Ordering::Relaxed) >= PARKED_LIMIT {
            PARKED_N.fetch_sub(1, Ordering::Relaxed);
            return;
        }
        parked()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(std::mem::take(&mut self.key))
            .or_default()
            .push(archive);
    }
}

fn read_archive_entry(
    archive_path: &Path,
    entry_name: &str,
    revision: u64,
    expected: Option<(u32, u64)>,
    limit: Option<usize>,
) -> Result<Vec<u8>, String> {
    let mut lease = ArchiveLease::take(archive_path, revision)?;
    let mut entry = lease.archive_mut().by_name(entry_name).map_err(|error| {
        format!("cannot open IWD entry {entry_name} in {archive_path:?}: {error}")
    })?;
    if expected.is_some_and(|(crc, size)| entry.crc32() != crc || entry.size() != size) {
        return Err("archive changed during its publication lifetime".into());
    }
    read_entry_bytes(&mut entry, limit)
        .map_err(|error| format!("cannot read IWD entry {entry_name} in {archive_path:?}: {error}"))
}

fn read_entry_bytes<R: Read>(
    entry: &mut zip::read::ZipFile<'_, R>,
    limit: Option<usize>,
) -> Result<Vec<u8>, String> {
    crate::iwpack::note_raw_entry()?;
    let size = entry.size();
    // Bound a prefix before converting the archive's u64 size to usize.
    let want = limit.map_or(size, |limit| size.min(limit as u64));
    let capacity = usize::try_from(want)
        .map_err(|_| format!("IWD entry size {want} does not fit in memory"))?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(capacity)
        .map_err(|error| format!("cannot allocate {want} bytes for IWD entry: {error}"))?;
    entry
        .by_ref()
        .take(want)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() != capacity {
        return Err(format!(
            "IWD entry length mismatch: expected {want} bytes, read {}",
            bytes.len()
        ));
    }
    if want == size {
        // Take stops at its limit without asking zip for EOF. Probe once to
        // validate the CRC and reject extra data without growing the buffer.
        let mut extra = [0u8; 1];
        loop {
            match entry.read(&mut extra) {
                Ok(0) => break,
                Ok(_) => {
                    return Err(format!(
                        "IWD entry length mismatch: expected {want} bytes, entry has additional data"
                    ));
                }
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
    }
    Ok(bytes)
}

pub fn game_main_for_zone(zone_ff: &Path) -> Result<PathBuf, String> {
    for ancestor in zone_ff.ancestors() {
        let main = ancestor.join("main");
        if crate::iwpack::source_is_dir(&main) {
            return Ok(main);
        }
    }
    Err(format!(
        "no game tree with a `main/` directory above {}",
        zone_ff.display()
    ))
}

pub fn game_mains_by_root(games_root: &Path) -> Vec<Vec<PathBuf>> {
    crate::discover::search_roots(games_root)
        .into_iter()
        .map(|root| {
            let mut mains = Vec::new();
            let mut stack = vec![root];
            while let Some(dir) = stack.pop() {
                let main = dir.join("main");
                if crate::iwpack::source_is_dir(&main) {
                    mains.push(main);
                }
                if let Ok(entries) = crate::iwpack::source_directory(&dir) {
                    for path in entries.into_iter().flatten() {
                        if !crate::discover::is_not_game_dir(&path)
                            && crate::iwpack::source_is_dir(&path)
                        {
                            stack.push(path);
                        }
                    }
                }
            }
            mains.sort();
            mains.dedup();
            mains
        })
        .collect()
}

pub fn read_iwd_named(games_root: &Path, want: &str) -> Option<Vec<u8>> {
    let name = want.replace('\\', "/").to_ascii_lowercase();
    let revision = installation_revision(games_root);
    let key = crate::artifact_cache::cooked_key(
        "iwd_named",
        &[
            games_root.to_string_lossy().as_bytes(),
            &revision.to_le_bytes(),
            name.as_bytes(),
        ],
    );
    if let Some(cooked) = crate::iwpack::selected_product("iwd_named", &key) {
        match &cooked[..] {
            [0] => return None,
            [1, bytes @ ..] => return Some(bytes.to_vec()),
            _ => {}
        }
    }
    if crate::iwpack::selected_pack_active() {
        return None;
    }
    let value = read_iwd_named_uncached(games_root, want);
    if crate::iwpack::recording() {
        let mut bytes = Vec::with_capacity(1 + value.as_ref().map_or(0, Vec::len));
        bytes.push(u8::from(value.is_some()));
        if let Some(value) = value.as_ref() {
            bytes.extend_from_slice(value);
        }
        let _ = crate::cache_put("iwd_named", &key, &bytes);
    }
    value
}

fn read_iwd_named_uncached(games_root: &Path, want: &str) -> Option<Vec<u8>> {
    let want = want.replace('\\', "/");
    let mut stack: Vec<_> = crate::discover::search_roots(games_root)
        .into_iter()
        .rev()
        .collect();
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut paths = entries
            .flatten()
            .map(|entry| entry.path())
            .collect::<Vec<_>>();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                if !crate::discover::is_not_game_dir(&path) {
                    stack.push(path);
                }
                continue;
            }
            if !is_iwd_archive(&path) {
                continue;
            }
            let Ok(mut lease) = ArchiveLease::take(&path, file_revision(&path)) else {
                continue;
            };
            let archive = lease.archive_mut();
            for index in 0..archive.len() {
                let Ok(mut entry) = archive.by_index(index) else {
                    continue;
                };
                if entry.name().replace('\\', "/").eq_ignore_ascii_case(&want)
                    && let Ok(bytes) = read_entry_bytes(&mut entry, None)
                {
                    return Some(bytes);
                }
            }
        }
    }
    None
}

pub fn inflate_zlib(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut decoder = flate2::write::ZlibDecoder::new(Vec::new());
    std::io::Write::write_all(&mut decoder, data)
        .map_err(|error| format!("zlib inflate: {error}"))?;
    decoder
        .finish()
        .map_err(|error| format!("zlib inflate: {error}"))
}

pub fn inflate_deflate(data: &[u8], limit: usize) -> Result<Vec<u8>, String> {
    let mut output = Vec::new();
    flate2::read::DeflateDecoder::new(data)
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut output)
        .map_err(|error| format!("deflate inflate: {error}"))?;
    if output.len() > limit {
        return Err(format!("deflate inflate exceeds {limit} bytes"));
    }
    Ok(output)
}

#[derive(Debug, Default, Clone)]
pub struct IwdSoundIndex {
    dir: PathBuf,

    sounds: SoundIndexStorage,
}

#[derive(Debug, Clone)]
enum SoundIndexStorage {
    Source(HashMap<String, (PathBuf, String)>),
    Cooked(cooked::CookedSoundIndex),
}

impl Default for SoundIndexStorage {
    fn default() -> Self {
        Self::Source(HashMap::new())
    }
}

fn sound_key(relative: &str) -> String {
    relative.replace('\\', "/").to_ascii_lowercase()
}

fn sound_rel_from_zip_name(name: &str, language: Option<&str>) -> Option<String> {
    let lower = name.replace('\\', "/").to_ascii_lowercase();
    let lower = language
        .and_then(|language| lower.strip_prefix(language)?.strip_prefix('/'))
        .unwrap_or(&lower);
    let rel = lower.strip_prefix("sound/")?;
    if rel.is_empty() {
        return None;
    }
    Some(rel.to_owned())
}

fn archive_language(path: &Path) -> Option<String> {
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    let (language, _) = stem.strip_prefix("localized_")?.rsplit_once('_')?;
    Some(language.to_owned())
}

impl IwdSoundIndex {
    pub fn open(directory: impl AsRef<Path>) -> Result<Self, String> {
        let directory = directory.as_ref();
        let revision = installation_revision(directory);
        if let Some(index) = cooked::open_sounds(directory, revision) {
            return Ok(index);
        }
        if crate::iwpack::selected_pack_active() {
            return Err(format!(
                "selected iwpack is missing sound index for {}",
                directory.display()
            ));
        }
        let mut archives = std::fs::read_dir(directory)
            .map_err(|e| format!("cannot read {}: {e}", directory.display()))?
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| is_iwd_archive(p))
            .collect::<Vec<_>>();
        archives.sort();

        let mut sounds = HashMap::new();
        for path in archives {
            let mut lease = ArchiveLease::take(&path, file_revision(&path))?;
            let archive = lease.archive_mut();
            let language = archive_language(&path);
            for name in archive.file_names() {
                let Some(rel) = sound_rel_from_zip_name(name, language.as_deref()) else {
                    continue;
                };
                sounds
                    .entry(rel)
                    .or_insert_with(|| (path.clone(), name.to_owned()));
            }
        }
        if cooked::store_sounds(directory, revision, &sounds).is_some()
            && let Some(index) = cooked::open_sounds(directory, revision)
        {
            return Ok(index);
        }
        if crate::iwpack::recording() {
            return Err(format!(
                "could not publish sound index for {}",
                directory.display()
            ));
        }
        Ok(Self {
            dir: directory.to_owned(),
            sounds: SoundIndexStorage::Source(sounds),
        })
    }

    pub fn indexed_dir(&self) -> &Path {
        &self.dir
    }

    pub fn sound_count(&self) -> usize {
        match &self.sounds {
            SoundIndexStorage::Source(sounds) => sounds.len(),
            SoundIndexStorage::Cooked(sounds) => sounds.len(),
        }
    }

    fn sound_location(&self, relative: &str) -> Option<(std::borrow::Cow<'_, Path>, &str)> {
        let name = sound_key(relative);
        match &self.sounds {
            SoundIndexStorage::Source(sounds) => {
                let (archive, entry) = sounds.get(&name)?;
                Some((std::borrow::Cow::Borrowed(archive.as_path()), entry))
            }
            SoundIndexStorage::Cooked(sounds) => {
                let (archive, entry) = sounds.lookup(&name)?;
                Some((std::borrow::Cow::Owned(self.dir.join(archive)), entry))
            }
        }
    }

    /// Stable cooked media identity, without inflating the archive entry.
    pub fn cooked_pcm_key(
        &self,
        relative: &str,
        family: crate::FamilyId,
        revision: u32,
    ) -> Option<String> {
        let (archive, entry) = self.sound_location(relative)?;
        let source_revision = file_revision(&archive);
        Some(crate::artifact_cache::cooked_key(
            "audio_stream",
            &[
                family.as_str().as_bytes(),
                archive.to_string_lossy().as_bytes(),
                entry.as_bytes(),
                &source_revision.to_le_bytes(),
                &revision.to_le_bytes(),
            ],
        ))
    }

    /// Source-only audio bytes. Packed consumers use cooked PCM products.
    pub fn read_sound_source(&self, relative: &str) -> Option<Result<Vec<u8>, String>> {
        let (archive, entry) = self.sound_location(relative)?;
        Some(read_archive_entry(
            &archive,
            entry,
            file_revision(&archive),
            None,
            None,
        ))
    }
}

pub fn installation_revision(root: &Path) -> u64 {
    crate::iwpack::source_revision(crate::iwpack::SourceKind::Installation, root, || {
        installation_revision_native(root)
    })
}

fn installation_revision_native(root: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    fn visit(
        path: &Path,
        seen: &mut std::collections::HashSet<PathBuf>,
        rows: &mut Vec<(PathBuf, u64)>,
    ) {
        let canonical = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        if !seen.insert(canonical) {
            return;
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            return;
        };
        let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        for path in paths {
            let Ok(meta) = std::fs::metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if !crate::discover::is_not_game_dir(&path) {
                    visit(&path, seen, rows);
                }
            } else if meta.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| matches!(ext.to_str(), Some("ff" | "iwd" | "ipak" | "iwi")))
            {
                rows.push((path.clone(), file_revision(&path)));
            }
        }
    }
    let mut rows = Vec::new();
    visit(root, &mut std::collections::HashSet::new(), &mut rows);
    rows.sort();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    rows.hash(&mut hash);
    hash.finish()
}

pub fn file_revision(path: &Path) -> u64 {
    crate::iwpack::source_revision(crate::iwpack::SourceKind::File, path, || {
        file_revision_native(path)
    })
}

fn file_revision_native(path: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hash);
        meta.modified().ok().hash(&mut hash);
        meta.created().ok().hash(&mut hash);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec()).hash(&mut hash);
        }
    }
    hash.finish()
}
