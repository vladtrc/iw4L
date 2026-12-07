use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use crate::discover::ensure_artifacts_dir;

fn cache_budget_bytes() -> u64 {
    static BUDGET: OnceLock<u64> = OnceLock::new();
    *BUDGET.get_or_init(|| {
        std::env::var("IW4L_CACHE_BUDGET_MIB")
            .ok()
            .and_then(|value| value.trim().parse::<u64>().ok())
            .unwrap_or(4096)
            << 20
    })
}

pub fn cache_get(kind: &str, key: &str) -> Option<Vec<u8>> {
    use crate::iwpack::{ProductRead, ProductSource};
    let mut file = match crate::iwpack::product_source(kind, key, ProductRead::Required) {
        ProductSource::Pack(bytes) => return bytes.map(|bytes| bytes.to_vec()),
        ProductSource::Loose => fs::File::open(cache_path(kind, key).ok()?).ok()?,
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    crate::iwpack::record_product_file(kind, key, &file, false);
    Some(bytes)
}

pub fn cache_open(kind: &str, key: &str) -> Option<fs::File> {
    if crate::iwpack::owns_product_kind(kind) {
        return None;
    }
    open_loose(kind, key)
}

pub(crate) fn open_loose(kind: &str, key: &str) -> Option<fs::File> {
    let file = fs::File::open(cache_path(kind, key).ok()?).ok()?;
    crate::iwpack::record_product_file(kind, key, &file, false);
    Some(file)
}

pub fn cache_put(kind: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
    cache_put_with(kind, key, |file| file.write_all(bytes))
}

thread_local! {
    static WRITING: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub(crate) fn writing_product(kind: &str, key: &str) -> bool {
    WRITING.with(|rows| rows.borrow().iter().any(|(k, id)| k == kind && id == key))
}

struct ProductWrite;
impl ProductWrite {
    fn begin(kind: &str, key: &str) -> Result<Self, String> {
        if writing_product(kind, key) {
            return Err(format!("recursive cooked product {kind}/{key}"));
        }
        WRITING.with(|rows| rows.borrow_mut().push((kind.to_owned(), key.to_owned())));
        Ok(Self)
    }
}

impl Drop for ProductWrite {
    fn drop(&mut self) {
        WRITING.with(|rows| { rows.borrow_mut().pop(); });
    }
}

pub fn cache_put_with(
    kind: &str,
    key: &str,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    if crate::iwpack::owns_product_kind(kind) {
        return Err(format!("selected iwpack is immutable: {kind}/{key}"));
    }
    let path = cache_path(kind, key)?;
    let _writing = ProductWrite::begin(kind, key)?;
    let Some(parent) = path.parent() else {
        return Err(format!("cache path has no directory: {}", path.display()));
    };
    fs::create_dir_all(parent)
        .map_err(|error| format!("cache mkdir {}: {error}", parent.display()))?;

    let tmp = unique_temp(parent, key)?;
    let write = (|| -> std::io::Result<fs::File> {
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        write(&mut file)?;
        Ok(file)
    })();
    let file = match write {
        Ok(file) => file,
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            return Err(format!("cache write {}: {error}", tmp.display()));
        }
    };

    let published = match fs::rename(&tmp, &path) {
        Ok(()) => file,
        Err(_) if path.exists() => {
            let _ = fs::remove_file(&tmp);
            fs::File::open(&path).map_err(|error| format!("cache open {}: {error}", path.display()))?
        }
        Err(error) => {
            let _ = fs::remove_file(&tmp);
            return Err(format!("cache rename {} -> {}: {error}", tmp.display(), path.display()));
        }
    };
    crate::iwpack::record_product_file(kind, key, &published, true);
    if !crate::iwpack::recording() { request_sweep(); }
    Ok(())
}

fn unique_temp(parent: &Path, key: &str) -> Result<PathBuf, String> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let n = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Ok(parent.join(format!("{key}.{}.{n:x}.tmp", std::process::id())))
}

pub struct CacheFlight {
    key: String,
}

fn inflight() -> &'static (Mutex<HashSet<String>>, Condvar) {
    static INFLIGHT: OnceLock<(Mutex<HashSet<String>>, Condvar)> = OnceLock::new();
    INFLIGHT.get_or_init(|| (Mutex::new(HashSet::new()), Condvar::new()))
}

#[must_use]
pub fn cache_flight(kind: &str, key: &str) -> CacheFlight {
    let key = format!("{kind}/{key}");
    let (lock, signal) = inflight();
    let mut live = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    while live.contains(&key) {
        live = signal
            .wait(live)
            .unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    live.insert(key.clone());
    CacheFlight { key }
}

impl Drop for CacheFlight {
    fn drop(&mut self) {
        let (lock, signal) = inflight();
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.key);
        signal.notify_all();
    }
}

pub(crate) fn cache_path(kind: &str, key: &str) -> Result<PathBuf, String> {
    if !kind_ok(kind) || !key_ok(key) {
        return Err("cache kind/key must be ascii [0-9a-z._-]".into());
    }
    let root = ensure_artifacts_dir()?;
    Ok(root
        .join("cache")
        .join(kind)
        .join(&key[..2.min(key.len())])
        .join(key))
}

pub(crate) fn kind_ok(kind: &str) -> bool {
    !kind.is_empty() && kind.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

pub(crate) fn key_ok(key: &str) -> bool {
    !key.is_empty()
        && key != "." && key != ".."
        && key.len() < 200
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn request_sweep() {
    static SWEPT: std::sync::Once = std::sync::Once::new();
    SWEPT.call_once(|| {
        let Ok(root) = ensure_artifacts_dir() else {
            return;
        };

        let _ = std::thread::Builder::new()
            .name("iw4l cache sweep".to_owned())
            .spawn(move || sweep(&root.join("cache"), cache_budget_bytes()));
    });
}

fn sweep(cache: &Path, budget: u64) {
    let mut entries = Vec::new();
    let mut total = 0u64;
    let stale_temp = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    let mut stack = vec![cache.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(listing) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in listing.filter_map(Result::ok) {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                stack.push(path);
                continue;
            }
            let modified = meta.modified().unwrap_or(std::time::UNIX_EPOCH);

            if path.extension().is_some_and(|ext| ext == "tmp") {
                if modified < stale_temp {
                    let _ = fs::remove_file(&path);
                }
                continue;
            }
            total += meta.len();
            entries.push((modified, meta.len(), path));
        }
    }
    if total <= budget {
        return;
    }
    entries.sort_by_key(|(modified, _, _)| *modified);
    let mut freed = 0u64;
    let mut dropped = 0usize;
    for (_, len, path) in entries {
        if total - freed <= budget {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            freed += len;
            dropped += 1;
        }
    }
    diag::info!(
        Zone,
        "artifact cache sweep: {} MiB over {} MiB budget — evicted {dropped} files ({} MiB)",
        total >> 20,
        budget >> 20,
        freed >> 20
    );
}

const KEY_SALT: &[u8; 8] = b"IWLCOOK1";

/// Compute a 128-bit hex content-addressed key from domain + ordered byte slices.
pub fn cooked_key(domain: &str, parts: &[&[u8]]) -> String {
    let mut h1 = fnv1a64(domain.as_bytes());
    let mut h2 = fnv1a64(KEY_SALT);
    for part in parts {
        let len = (part.len() as u64).to_le_bytes();
        h1 = fnv1a64_more(h1, &len);
        h1 = fnv1a64_more(h1, part);
        h2 = fnv1a64_more(h2, part);
        h2 = fnv1a64_more(h2, &len);
    }
    format!("{h1:016x}{h2:016x}")
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    fnv1a64_more(0xcbf29ce484222325u64, bytes)
}

pub fn fnv1a64_more(mut hash: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}
