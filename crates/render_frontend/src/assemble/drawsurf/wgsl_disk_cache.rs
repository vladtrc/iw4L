use std::collections::{BTreeMap, HashMap};
use asset_transport::cooked_bundle::{CookedBundle, CookedRows};
use render_frame::CompiledPassWgsl;
use std::sync::Arc;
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
struct PackContents {
    mapped: Option<Arc<CookedBundle>>,
    additions: HashMap<u64, CookedRows<u8>>,
}

impl PackContents {
    fn get(&self, hash: u64) -> Option<CookedRows<u8>> {
        self.additions.get(&hash).cloned()
            .or_else(|| CookedRows::from_section(self.mapped.as_ref()?.clone(), hash))
    }

    fn persist(self) {
        let mut sections: BTreeMap<u64, &[u8]> = self.mapped.as_ref()
            .into_iter().flat_map(|bundle| bundle.sections()).collect();
        sections.extend(self.additions.iter().map(|(&id, bytes)| (id, bytes.as_slice())));
        if !sections.is_empty() {
            let _ = CookedBundle::write_cached("wgsl_bundle", "all", WGSL_CACHE_FORMAT, sections);
        }
    }
}

static PACK_MAP: RwLock<Option<PackContents>> = RwLock::new(None);
static PACK_ADDITIONS: Mutex<Vec<(u64, CookedRows<u8>)>> = Mutex::new(Vec::new());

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
    let mapped = CookedBundle::open_cached("wgsl_bundle", "all", WGSL_CACHE_FORMAT).map(Arc::new);
    let mut contents = PackContents { mapped, additions: HashMap::new() };
    // One-time migration from the older single-blob pack.
    if contents.mapped.is_none()
        && let Some(blob) = asset_transport::cooked_vault::cooked_cas_get("wgsl_pack", WGSL_CACHE_FORMAT, "all")
    {
        if let Some((cnt_bytes, mut rest)) = blob.split_at_checked(4) {
            let count = u32::from_le_bytes(cnt_bytes.try_into().unwrap()) as usize;
            for _ in 0..count {
                let Some((k_bytes, r1)) = rest.split_at_checked(8) else { break };
                let Some((l_bytes, r2)) = r1.split_at_checked(4) else { break };
                let len = u32::from_le_bytes(l_bytes.try_into().unwrap()) as usize;
                let Some((v_bytes, r3)) = r2.split_at_checked(len) else { break };
                let key = u64::from_le_bytes(k_bytes.try_into().unwrap());
                contents.additions.insert(key, v_bytes.to_vec().into());
                rest = r3;
            }
            PACK_DIRTY.store(true, Ordering::Release);
        }
    }
    IO_NS.fetch_add(started.elapsed().as_nanos() as u64, Ordering::Relaxed);
    *guard = Some(contents);
    PACK_LOADED.store(true, Ordering::Release);
}

/// Persist any newly loaded/compiled WGSL modules into the single-file
/// `cooked_vault` pack and release the lookup directory; admitted ports keep
/// only the immutable mapping they actually reference.
pub fn flush_and_release_pack() {
    let additions = {
        let mut add = PACK_ADDITIONS.lock().unwrap_or_else(|p| p.into_inner());
        std::mem::take(&mut *add)
    };
    let mut guard = PACK_MAP.write().unwrap_or_else(|p| p.into_inner());
    if let Some(mut contents) = guard.take() {
        let dirty = PACK_DIRTY.swap(false, Ordering::AcqRel) || !additions.is_empty();
        contents.additions.extend(additions);
        if dirty {
            // No consolidated payload allocation: write borrowed mapped rows and
            // newly compiled rows directly to the new atomic bundle.
            let _ = std::thread::Builder::new().name("wgsl-bundle-put".into())
                .spawn(move || contents.persist());
        }
    }
    PACK_LOADED.store(false, Ordering::Release);
}

pub fn load(pair: RuntimeShaderPair, owner: &str, backend_key: &[u8]) -> Option<CompiledPassWgsl> {
    let hash = cache_hash(pair, owner, backend_key);
    ensure_pack_loaded();
    {
        let guard = PACK_MAP.read().unwrap_or_else(|p| p.into_inner());
        if let Some(bytes) = guard.as_ref().and_then(|m| m.get(hash))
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
    let bytes: CookedRows<u8> = bytes.into();
    let module = decode(bytes.clone())?;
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
    let bytes: CookedRows<u8> = encode(module).into();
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

fn decode(bytes: CookedRows<u8>) -> Option<CompiledPassWgsl> {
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
    let end = HEADER_LEN.checked_add(source_len)?;
    CompiledPassWgsl::from_cached(bytes, HEADER_LEN..end, [
        attribute_count, varying_count, vertex_constant_len, pixel_constant_len, sampler_count,
    ])
}
