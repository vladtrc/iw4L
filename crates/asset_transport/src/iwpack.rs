//! Immutable, versioned map product pack. Entry ranges share one read-only mmap.
//! The directory is checked before exposing any range; payload checksums are
//! checked on demand so high-mip pages need not be faulted at pack open.
use crate::cooked_bundle::MappedCache;
use bytemuck::{Pod, Zeroable};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::Path,
};

const MAGIC: [u8; 8] = *b"IWPACK01";
const ALIGN: usize = 16;
const BLAKE3_CHECKSUM: [u8; 8] = [1, 0, 0, 0, 0, 0, 0, 0];

fn product_checksum(bytes: &[u8]) -> [u8; 8] {
    blake3::hash(bytes).as_bytes()[..8].try_into().expect("checksum width")
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Header {
    magic: [u8; 8],
    count: [u8; 8],
    names_len: [u8; 8],
    reserved: [u8; 8],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Row {
    name_start: [u8; 8],
    name_len: [u8; 8],
    data_start: [u8; 8],
    data_len: [u8; 8],
    checksum: [u8; 8],
}
fn num(n: [u8; 8]) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(n)).ok()
}
fn enc(n: usize) -> [u8; 8] {
    (n as u64).to_le_bytes()
}
fn align(n: usize) -> Option<usize> {
    n.checked_add(ALIGN - 1).map(|n| n & !(ALIGN - 1))
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid .iwpack directory")
}
fn good_name(s: &str) -> bool {
    s.split_once('/').is_some_and(|(kind, key)| {
        crate::artifact_cache::kind_ok(kind)
            && crate::artifact_cache::key_ok(key)
            && packable(kind)
    })
}

#[derive(Debug)]
pub struct IwPack {
    map: MappedCache,
    count: usize,
    names_start: usize,
    verified: Box<[std::sync::atomic::AtomicU8]>,
}
impl IwPack {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let map = MappedCache::from_file(&file).ok_or_else(invalid)?;
        Self::validate(map).ok_or_else(invalid)
    }
    fn validate(map: MappedCache) -> Option<Self> {
        let h: &Header = bytemuck::try_from_bytes(map.get(..size_of::<Header>())?).ok()?;
        if h.magic != MAGIC || h.reserved != BLAKE3_CHECKSUM {
            return None;
        }
        let count = num(h.count)?;
        if count == 0 {
            return None;
        }
        let names_start = size_of::<Header>().checked_add(count.checked_mul(size_of::<Row>())?)?;
        let names_end = names_start.checked_add(num(h.names_len)?)?;
        map.get(..names_end)?;
        let pack = Self {
            map,
            count,
            names_start,
            verified: (0..count)
                .map(|_| std::sync::atomic::AtomicU8::new(0))
                .collect(),
        };
        let mut previous = None;
        let mut name_cursor = names_start;
        let mut data_cursor = align(names_end)?;
        let mut last_end = names_end;
        for row in pack.rows() {
            let start = num(row.name_start)?;
            let end = start.checked_add(num(row.name_len)?)?;
            if start != name_cursor || end > names_end {
                return None;
            }
            let name = pack.name(row)?;
            if !good_name(name) || previous.is_some_and(|p| p >= name) {
                return None;
            }
            previous = Some(name);
            name_cursor = end;
            let offset = num(row.data_start)?;
            let end = offset.checked_add(num(row.data_len)?)?;
            if offset != data_cursor || end > pack.map.len() {
                return None;
            }
            last_end = end;
            data_cursor = align(end)?;
        }
        if name_cursor != names_end || last_end != pack.map.len() {
            return None;
        }
        Some(pack)
    }
    fn rows(&self) -> &[Row] {
        bytemuck::cast_slice(&self.map[size_of::<Header>()..self.names_start])
    }
    fn name(&self, row: &Row) -> Option<&str> {
        let start = num(row.name_start)?;
        std::str::from_utf8(
            self.map
                .get(start..start.checked_add(num(row.name_len)?)?)?,
        )
        .ok()
    }
    pub fn len(&self) -> usize {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.rows()
            .iter()
            .map(|row| self.name(row).expect("validated pack name"))
    }
    fn contains(&self, kind: &str, key: &str) -> bool {
        let name = format!("{kind}/{key}");
        self.rows().binary_search_by(|row| self.name(row).expect("validated name").cmp(&name)).is_ok()
    }

    pub fn get(&self, kind: &str, key: &str) -> Option<MappedCache> {
        let name = format!("{kind}/{key}");
        let rows = self.rows();
        let index = rows
            .binary_search_by(|r| self.name(r).expect("validated name").cmp(&name))
            .ok()?;
        let row = &rows[index];
        let start = num(row.data_start)?;
        let slice = self
            .map
            .view(start..start.checked_add(num(row.data_len)?)?)?;
        let verified = &self.verified[index];
        let valid = match verified.load(Ordering::Acquire) {
            1 => true,
            2 => false,
            _ => {
                let valid = product_checksum(&slice) == row.checksum;
                verified.store(if valid { 1 } else { 2 }, Ordering::Release);
                valid
            }
        };
        valid.then_some(slice)
    }

    /// Offline validation of every payload; runtime admission remains lazy.
    pub fn verify_all(&self) -> Result<(), String> {
        for name in self.names() {
            let (kind, key) = name.split_once('/').expect("validated pack name");
            if self.get(kind, key).is_none() {
                return Err(format!("invalid cooked product {name}"));
            }
        }
        Ok(())
    }

    fn release_load_products(&self) {
        let mut run: Option<std::ops::Range<usize>> = None;
        for row in self.rows() {
            let kind = self.name(row).and_then(|name| name.split_once('/')).map(|pair| pair.0);
            let release = matches!(kind, Some(
                "mips" | "mip_tail" | "cubemap" | "texel_payload" | "common_products" | "loaded_world" |
                "compiled_ports" | "ui_menu_catalog" | "material_table" |
                "startup_material"
            ));
            if release {
                let start = num(row.data_start).expect("validated product start");
                let end = start + num(row.data_len).expect("validated product length");
                if let Some(range) = &mut run {
                    range.end = end;
                } else {
                    run = Some(start..end);
                }
            } else if let Some(range) = run.take() {
                self.map.release_clean_range(range);
            }
        }
        if let Some(range) = run {
            self.map.release_clean_range(range);
        }
    }

    /// Publish a pack from the exact set of immutable cooked entries used by
    /// the cooker. Only runtime-addressable cooked product kinds are accepted.
    pub fn write(
        path: &Path,
        entries: impl IntoIterator<Item = (String, MappedCache)>,
    ) -> io::Result<()> {
        let mut entries: Vec<_> = entries.into_iter().collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        if entries.is_empty()
            || entries.iter().any(|(name, _)| !good_name(name))
            || entries.windows(2).any(|w| w[0].0 == w[1].0)
        {
            return Err(invalid());
        }
        let names_start = size_of::<Header>()
            .checked_add(
                entries
                    .len()
                    .checked_mul(size_of::<Row>())
                    .ok_or_else(invalid)?,
            )
            .ok_or_else(invalid)?;
        let names_len = entries
            .iter()
            .try_fold(0usize, |a, (name, _)| a.checked_add(name.len()))
            .ok_or_else(invalid)?;
        let names_end = names_start.checked_add(names_len).ok_or_else(invalid)?;
        let mut data_cursor = align(names_end).ok_or_else(invalid)?;
        let mut name_cursor = names_start;
        let mut rows = Vec::with_capacity(entries.len());
        for (name, data) in &entries {
            rows.push(Row {
                name_start: enc(name_cursor),
                name_len: enc(name.len()),
                data_start: enc(data_cursor),
                data_len: enc(data.len()),
                checksum: product_checksum(data),
            });
            name_cursor += name.len();
            data_cursor = align(data_cursor.checked_add(data.len()).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
        }
        let header = Header {
            magic: MAGIC,
            count: enc(entries.len()),
            names_len: enc(names_len),
            reserved: BLAKE3_CHECKSUM,
        };
        let parent = path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let tmp = parent.join(format!(
            ".iwpack-{}-{}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let result = (|| {
            let mut out = OpenOptions::new().create_new(true).write(true).open(&tmp)?;
            out.write_all(bytemuck::bytes_of(&header))?;
            out.write_all(bytemuck::cast_slice(&rows))?;
            for (name, _) in &entries {
                out.write_all(name.as_bytes())?;
            }
            let mut cursor = names_end;
            for (row, (_, data)) in rows.iter().zip(&entries) {
                let next = num(row.data_start).ok_or_else(invalid)?;
                out.write_all(&[0; ALIGN][..next - cursor])?;
                out.write_all(data)?;
                cursor = next + data.len();
            }
            out.sync_all()?;
            drop(out);
            // Do not overwrite another writer's published immutable pack.
            std::fs::hard_link(&tmp, path)?;
            std::fs::remove_file(&tmp)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(tmp);
        }
        result
    }
}

/// An immutable map selection. Products retain their mmap independently, so
/// replacing the selection never invalidates admitted rows or texels.
#[derive(Clone, Debug, Default)]
pub struct PackSelection(Option<std::sync::Arc<SelectedPack>>);

#[derive(Debug)]
struct SelectedPack {
    id: u64,
    path: std::path::PathBuf,
    pack: IwPack,
}

#[derive(Default)]
struct ActivePack {
    selection: PackSelection,
    leases: usize,
    error: Option<String>,
}

static ACTIVE: std::sync::OnceLock<std::sync::RwLock<ActivePack>> = std::sync::OnceLock::new();
static NEXT_SELECTION: AtomicU64 = AtomicU64::new(1);

fn active() -> &'static std::sync::RwLock<ActivePack> {
    ACTIVE.get_or_init(|| {
        let mut state = ActivePack::default();
        // Preserve explicit selection for non-launcher/headless library users.
        if let Some(path) = std::env::var_os("IW4L_PACK") {
            match PackSelection::open_new(path.into()) {
                Ok(selection) => state.selection = selection,
                Err(error) => state.error = Some(error),
            }
        }
        std::sync::RwLock::new(state)
    })
}

thread_local! {
    static SCOPED: std::cell::RefCell<Option<PackSelection>> = const { std::cell::RefCell::new(None) };
}

struct ScopedPack(Option<PackSelection>);
impl Drop for ScopedPack {
    fn drop(&mut self) {
        SCOPED.with(|slot| *slot.borrow_mut() = self.0.take());
    }
}

impl PackSelection {
    pub fn open(path: std::path::PathBuf) -> Result<Self, String> {
        let current = current_selection();
        if current.path() == Some(path.as_path()) {
            return Ok(current);
        }
        Self::open_new(path)
    }

    fn open_new(path: std::path::PathBuf) -> Result<Self, String> {
        let pack = IwPack::open(&path)
            .map_err(|e| format!("iwpack {}: {e}", path.display()))?;
        diag::info!(Zone, "iwpack: opened {} ({} products)", path.display(), pack.len());
        static REPORT: std::sync::Once = std::sync::Once::new();
        REPORT.call_once(|| diag::exit::at_exit(report_access));
        Ok(Self(Some(std::sync::Arc::new(SelectedPack {
            id: NEXT_SELECTION.fetch_add(1, Ordering::Relaxed),
            path,
            pack,
        }))))
    }

    pub fn id(&self) -> u64 {
        self.0.as_ref().map_or(0, |selection| selection.id)
    }

    pub fn path(&self) -> Option<&Path> {
        self.0.as_ref().map(|selection| selection.path.as_path())
    }

    /// Synchronous discovery and persistent media workers can pin their own
    /// pack without changing the active process-wide selection.
    pub fn scope<T>(&self, work: impl FnOnce() -> T) -> T {
        let previous = SCOPED.with(|slot| slot.replace(Some(self.clone())));
        let _guard = ScopedPack(previous);
        work()
    }

    pub fn validate(&self) -> Result<(), String> {
        if strict_requested() && self.0.is_none() {
            return Err("strict packed runtime requires an iwpack".into());
        }
        Ok(())
    }
}

pub fn current_selection() -> PackSelection {
    SCOPED.with(|slot| slot.borrow().clone()).unwrap_or_else(|| {
        active().read().unwrap_or_else(std::sync::PoisonError::into_inner).selection.clone()
    })
}

pub fn selection_id() -> u64 {
    current_selection().id()
}

/// Publish only after old asynchronous loader work retires.
pub fn try_activate(selection: &PackSelection) -> bool {
    let mut state = active().write().unwrap_or_else(std::sync::PoisonError::into_inner);
    if state.selection.id() == selection.id() {
        return true;
    }
    if state.leases != 0 {
        return false;
    }
    state.selection = selection.clone();
    state.error = None;
    diag::info!(Zone, "iwpack: active {}", selection.path().map_or_else(|| "source".to_owned(), |p| p.display().to_string()));
    true
}

/// Pin the active selection for a loader future, including its synchronous
/// work on other pool threads.
pub struct LoadPackLease;

pub fn lease_active() -> LoadPackLease {
    let mut state = active().write().unwrap_or_else(std::sync::PoisonError::into_inner);
    state.leases += 1;
    LoadPackLease
}

impl Drop for LoadPackLease {
    fn drop(&mut self) {
        let mut state = active().write().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.leases -= 1;
    }
}

pub fn strict_requested() -> bool {
    std::env::var_os("IW4L_PACK_STRICT").is_some_and(|value| value == "1")
}

pub fn validate_selection() -> Result<(), String> {
    let error = active().read().unwrap_or_else(std::sync::PoisonError::into_inner).error.clone();
    if let Some(error) = error {
        return Err(error);
    }
    current_selection().validate()
}

/// Encoded load products and uploaded GPU texels have no CPU residency requirement.
pub fn release_load_products() {
    if let Some(selection) = current_selection().0 {
        selection.pack.release_load_products();
    }
}

use std::sync::atomic::{AtomicU64, Ordering};
static HITS: AtomicU64 = AtomicU64::new(0);
static MISSES: AtomicU64 = AtomicU64::new(0);
static RAW_ZONES: AtomicU64 = AtomicU64::new(0);
static RAW_ARCHIVES: AtomicU64 = AtomicU64::new(0);
static RAW_ENTRIES: AtomicU64 = AtomicU64::new(0);
fn note_raw(counter: &AtomicU64, source: &str) -> Result<(), String> {
    if selected_pack_active() {
        counter.fetch_add(1, Ordering::Relaxed);
        return Err(format!("selected iwpack refused raw {source}"));
    }
    Ok(())
}
pub(crate) fn note_raw_zone(path: &Path) -> Result<(), String> {
    if selected_pack_active() {
        diag::info!(Zone, "iwpack: raw zone walk {}", path.display());
    }
    note_raw(&RAW_ZONES, "zone walk")
}
pub(crate) fn note_raw_zone_header(path: &Path) -> Result<(), String> {
    if selected_pack_active() {
        diag::info!(Zone, "iwpack: raw zone header {}", path.display());
    }
    note_raw(&RAW_ZONES, "zone header")
}
pub(crate) fn note_raw_archive() -> Result<(), String> {
    note_raw(&RAW_ARCHIVES, "IWD archive")
}
pub(crate) fn note_raw_entry() -> Result<(), String> {
    note_raw(&RAW_ENTRIES, "IWD entry")
}

fn report_access() {
    diag::info!(
        Zone,
        "iwpack: product accesses hits={} fallback={}",
        HITS.load(Ordering::Relaxed),
        MISSES.load(Ordering::Relaxed)
    );
    diag::info!(
        Zone,
        "iwpack: raw sources zones={} archives={} entries={}",
        RAW_ZONES.load(Ordering::Relaxed),
        RAW_ARCHIVES.load(Ordering::Relaxed),
        RAW_ENTRIES.load(Ordering::Relaxed)
    );
}

/// Read a product only from the explicitly selected map pack. A missing
/// product is not a claim that its fallback is already cooked.
pub fn selected_pack_active() -> bool {
    current_selection().0.is_some()
}

pub fn selected_contains(kind: &str, key: &str) -> bool {
    current_selection().0.is_some_and(|selection| selection.pack.contains(kind, key))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProductRead {
    Required,
    Optional,
    Reference,
}

pub(crate) enum ProductSource {
    Loose,
    Pack(Option<MappedCache>),
}

/// Resolve against one selection snapshot. A missing pack-owned product
/// must not be reinterpreted as a loose-cache hit after a scope change.
pub(crate) fn product_source(kind: &str, key: &str, read: ProductRead) -> ProductSource {
    let Some(selection) = current_selection().0 else {
        return ProductSource::Loose;
    };
    if !packable(kind) {
        return if read == ProductRead::Required { ProductSource::Loose } else { ProductSource::Pack(None) };
    }
    if read == ProductRead::Optional && !selection.pack.contains(kind, key) {
        return ProductSource::Pack(None);
    }
    ProductSource::Pack(read_selected(&selection, kind, key))
}

pub fn selected_product(kind: &str, key: &str) -> Option<MappedCache> {
    if !packable(kind) {
        return None;
    }
    let selection = current_selection().0?;
    read_selected(&selection, kind, key)
}

fn read_selected(selection: &SelectedPack, kind: &str, key: &str) -> Option<MappedCache> {
    let found = selection.pack.get(kind, key);
    if found.is_some() {
        HITS.fetch_add(1, Ordering::Relaxed);
    } else {
        MISSES.fetch_add(1, Ordering::Relaxed);
        diag::info!(Zone, "iwpack: missing product {kind}/{key} in {}", selection.path.display());
    }
    found
}

/// Packed kinds never fall back to a loose cache while a map is selected.
pub(crate) fn owns_product_kind(kind: &str) -> bool {
    packable(kind) && selected_pack_active()
}

// Recording is explicitly enabled by the cooker. Store only successful cache
// hits/publications, not speculative paths or unrelated files in the cache.
struct Recording {
    target: std::path::PathBuf,
    products: std::collections::BTreeMap<(String, String), Result<MappedCache, String>>,
}
static RECORDING: std::sync::Mutex<Option<Recording>> = std::sync::Mutex::new(None);

pub fn begin_recording(target: std::path::PathBuf) -> Result<(), String> {
    if target.exists() {
        return Err(format!("iwpack already exists: {}", target.display()));
    }
    if selected_pack_active() || std::env::var_os("IW4L_PACK").is_some() {
        return Err("cannot record while an iwpack is selected".into());
    }
    let mut recording = RECORDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if recording.is_some() {
        return Err("iwpack recording already started".into());
    }
    *recording = Some(Recording { target, products: Default::default() });
    static EXIT_HOOK: std::sync::Once = std::sync::Once::new();
    EXIT_HOOK.call_once(|| diag::exit::at_exit(finish_on_exit));
    Ok(())
}

pub fn recording() -> bool {
    RECORDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner).is_some()
}

fn packable(kind: &str) -> bool {
    matches!(
        kind,
        "world_geometry"
            | "clip_geometry"
            | "light_grid"
            | "material_table"
            | "mips"
            | "mip_tail"
            | "mip_reject"
            | "cubemap"
            | "compiled_ports"
            | "localize"
            | "typed_rows"
            | "texel_payload"
            | "zone_envelope"
            | "loaded_world"
            | "common_products"
            | "startup_material"
            | "ui_menu_catalog"
            | "audio_catalog"
            | "audio_bank"
            | "audio_stream"
            | "audio_stream_reject"
            | "map_entities"
            | "static_draws"
            | "gpu_materials"
            | "iwd_image_index"
            | "iwd_sound_index"
            | "iwd_named"
    )
}

/// Pin the exact published inode while cooking. A concurrent cache sweep
/// may unlink the loose name, but cannot change bytes of this mapping.
pub(crate) fn record_product_file(kind: &str, key: &str, file: &File, replace: bool) {
    if !packable(kind) { return; }
    let mut state = RECORDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(recording) = state.as_mut() else { return; };
    let id = (kind.to_owned(), key.to_owned());
    if replace || !recording.products.contains_key(&id) {
        recording.products.insert(id, MappedCache::from_file(file)
            .ok_or_else(|| format!("cannot pin cooked product {kind}/{key}")));
    }
}

pub(crate) fn record_product_mapping(kind: &str, key: &str, data: MappedCache) {
    if !packable(kind) { return; }
    let mut state = RECORDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(recording) = state.as_mut() else { return; };
    recording.products.entry((kind.to_owned(), key.to_owned())).or_insert(Ok(data));
}

/// Finalize the current recording after all producers have retired.
/// Returns publication failures to the caller rather than only logging them
/// during process exit. No recorded products survive into the next session.
pub fn finish_recording() -> Result<Option<usize>, String> {
    let mut state = RECORDING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(recording) = state.take() else {
        return Ok(None);
    };
    let entries = recording.products.into_iter()
        .map(|((kind, key), data)| Ok((format!("{kind}/{key}"), data?)))
        .collect::<Result<Vec<_>, String>>()?;
    let count = entries.len();
    IwPack::write(&recording.target, entries).map_err(|e| e.to_string())?;
    diag::info!(Zone, "iwpack: wrote {} with {count} products", recording.target.display());
    Ok(Some(count))
}

fn finish_on_exit() {
    if let Err(e) = finish_recording() {
        diag::error!(Zone, "iwpack: recording failed: {e}");
    }
}
