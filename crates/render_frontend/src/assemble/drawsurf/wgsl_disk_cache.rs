use std::collections::HashMap;
use std::sync::{Mutex, RwLock};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use d3d9_sm3::PassWgsl;

use super::material_runtime::RuntimeShaderPair;

// Bump when emitted WGSL changes as well as when the binary format changes.
pub const WGSL_CACHE_FORMAT: u32 = 9;

const MAGIC: &[u8; 8] = b"IWLWGSL\n";
const HEADER_LEN: usize = MAGIC.len() + 7 * size_of::<u32>();

static HIT: AtomicU64 = AtomicU64::new(0);
static MISS: AtomicU64 = AtomicU64::new(0);
static IO_NS: AtomicU64 = AtomicU64::new(0);

static PACK_LOADED: AtomicBool = AtomicBool::new(false);
static PACK_DIRTY: AtomicBool = AtomicBool::new(false);
static PACK_MAP: RwLock<Option<HashMap<u64, Vec<u8>>>> = RwLock::new(None);
static PACK_ADDITIONS: Mutex<Vec<(u64, Vec<u8>)>> = Mutex::new(Vec::new());

pub fn stats() -> (u64, u64, f64) {
    (
        HIT.load(Ordering::Relaxed),
        MISS.load(Ordering::Relaxed),
        IO_NS.load(Ordering::Relaxed) as f64 / 1.0e6,
    )
}

fn ensure_pack_loaded() {
    if PACK_LOADED.load(Ordering::Acquire) {
        return;
    }
    let mut guard = PACK_MAP.write().unwrap_or_else(|p| p.into_inner());
    if PACK_LOADED.load(Ordering::Relaxed) {
        return;
    }
    let started = std::time::Instant::now();
    let mut map = HashMap::new();
    if let Some(blob) =
        asset_transport::cooked_vault::cooked_cas_get("wgsl_pack", WGSL_CACHE_FORMAT, "all")
    {
        let mut cur = blob.as_slice();
        if let Some((cnt_bytes, mut rest)) = cur.split_at_checked(4) {
            let count = u32::from_le_bytes(cnt_bytes.try_into().unwrap()) as usize;
            map.reserve(count);
            for _ in 0..count {
                let Some((k_bytes, r1)) = rest.split_at_checked(8) else {
                    break;
                };
                let Some((l_bytes, r2)) = r1.split_at_checked(4) else {
                    break;
                };
                let len = u32::from_le_bytes(l_bytes.try_into().unwrap()) as usize;
                let Some((v_bytes, r3)) = r2.split_at_checked(len) else {
                    break;
                };
                let key = u64::from_le_bytes(k_bytes.try_into().unwrap());
                map.insert(key, v_bytes.to_vec());
                rest = r3;
            }
            cur = rest;
            let _ = cur;
        }
        IO_NS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    }
    *guard = Some(map);
    PACK_LOADED.store(true, Ordering::Release);
}

/// Persist any newly loaded/compiled WGSL modules into the single-file
/// `cooked_vault` pack and release the in-memory map so it holds 0 MiB during play.
pub fn flush_and_release_pack() {
    let additions = {
        let mut add = PACK_ADDITIONS.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::take(&mut *add)
    };
    let mut guard = PACK_MAP.write().unwrap_or_else(|p| p.into_inner());
    if let Some(mut map) = guard.take() {
        let dirty = PACK_DIRTY.swap(false, Ordering::AcqRel) || !additions.is_empty();
        for (k, v) in additions {
            map.insert(k, v);
        }
        if dirty && !map.is_empty() {
            let total_bytes: usize = 4 + map.values().map(|v| 12 + v.len()).sum::<usize>();
            let mut blob = Vec::with_capacity(total_bytes);
            blob.extend_from_slice(&(map.len() as u32).to_le_bytes());
            for (k, v) in &map {
                blob.extend_from_slice(&k.to_le_bytes());
                blob.extend_from_slice(&(v.len() as u32).to_le_bytes());
                blob.extend_from_slice(v);
            }
            asset_transport::cooked_vault::cooked_cas_put_async(
                "wgsl_pack",
                WGSL_CACHE_FORMAT,
                "all".to_owned(),
                blob,
            );
        }
    }
    PACK_LOADED.store(false, Ordering::Release);
}

pub fn load(pair: RuntimeShaderPair, owner: &str, backend_key: &[u8]) -> Option<PassWgsl> {
    let hash = cache_hash(pair, owner, backend_key);
    ensure_pack_loaded();
    {
        let guard = PACK_MAP.read().unwrap_or_else(|p| p.into_inner());
        if let Some(bytes) = guard.as_ref().and_then(|m| m.get(&hash))
            && let Some(module) = decode(bytes)
        {
            HIT.fetch_add(1, Ordering::Relaxed);
            return Some(module);
        }
    }
    let key = format!("{hash:016x}");
    let started = std::time::Instant::now();
    let bytes = assets::cache_get("wgsl", &key)?;
    IO_NS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    let module = decode(&bytes)?;
    if let Ok(mut add) = PACK_ADDITIONS.lock() {
        add.push((hash, bytes));
        PACK_DIRTY.store(true, Ordering::Release);
    }
    HIT.fetch_add(1, Ordering::Relaxed);
    Some(module)
}

pub fn store(pair: RuntimeShaderPair, owner: &str, backend_key: &[u8], module: &PassWgsl) {
    MISS.fetch_add(1, Ordering::Relaxed);
    let hash = cache_hash(pair, owner, backend_key);
    let key = format!("{hash:016x}");
    let bytes = encode(module);
    if let Ok(mut add) = PACK_ADDITIONS.lock() {
        add.push((hash, bytes.clone()));
        PACK_DIRTY.store(true, Ordering::Release);
    }
    let started = std::time::Instant::now();
    if let Err(error) = assets::cache_put("wgsl", &key, &bytes) {
        diag::warn!(World, "wgsl cache store {key}: {error}");
    }
    IO_NS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
}

fn cache_hash(pair: RuntimeShaderPair, owner: &str, backend_key: &[u8]) -> u64 {
    let mut hash = assets::fnv1a64(&WGSL_CACHE_FORMAT.to_le_bytes());
    hash = assets::fnv1a64_more(hash, &pair.vertex.program_hash.to_le_bytes());
    hash = assets::fnv1a64_more(hash, &pair.pixel.program_hash.to_le_bytes());
    hash = assets::fnv1a64_more(hash, &(owner.len() as u64).to_le_bytes());
    hash = assets::fnv1a64_more(hash, owner.as_bytes());
    assets::fnv1a64_more(hash, backend_key)
}

fn encode(module: &PassWgsl) -> Vec<u8> {
    let source = module.source.as_bytes();
    let mut out = Vec::with_capacity(HEADER_LEN + source.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&WGSL_CACHE_FORMAT.to_le_bytes());
    out.extend_from_slice(&(module.attribute_count as u32).to_le_bytes());
    out.extend_from_slice(&(module.varying_count as u32).to_le_bytes());
    out.extend_from_slice(&(module.vertex_constant_len as u32).to_le_bytes());
    out.extend_from_slice(&(module.pixel_constant_len as u32).to_le_bytes());
    out.extend_from_slice(&(module.sampler_count as u32).to_le_bytes());
    out.extend_from_slice(&(source.len() as u32).to_le_bytes());
    out.extend_from_slice(source);
    out
}

fn decode(bytes: &[u8]) -> Option<PassWgsl> {
    if bytes.len() < HEADER_LEN {
        return None;
    }
    if &bytes[..8] != MAGIC {
        return None;
    }
    let format = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if format != WGSL_CACHE_FORMAT {
        return None;
    }
    let attribute_count = u32::from_le_bytes(bytes[12..16].try_into().ok()?) as usize;
    let varying_count = u32::from_le_bytes(bytes[16..20].try_into().ok()?) as usize;
    let vertex_constant_len = u32::from_le_bytes(bytes[20..24].try_into().ok()?) as usize;
    let pixel_constant_len = u32::from_le_bytes(bytes[24..28].try_into().ok()?) as usize;
    let sampler_count = u32::from_le_bytes(bytes[28..32].try_into().ok()?) as usize;
    let source_len = u32::from_le_bytes(bytes[32..36].try_into().ok()?) as usize;
    let source = bytes.get(HEADER_LEN..)?.get(..source_len)?;
    let source = std::str::from_utf8(source).ok()?.to_owned();
    Some(PassWgsl {
        source,
        attribute_count,
        varying_count,
        vertex_constant_len,
        pixel_constant_len,
        sampler_count,
    })
}
