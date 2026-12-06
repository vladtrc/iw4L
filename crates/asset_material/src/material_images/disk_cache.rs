use super::decode::{DecodedMips, MipStorage, decode_iwi_mips};
use std::io::Write;
use asset_transport::cooked_bundle::MappedCache;
use std::sync::{Arc, OnceLock};

const MIP_CACHE_FORMAT: u32 = 3;
const MIP_MAGIC: &[u8; 8] = b"IWL1MIPS";
static TAIL_MIP_DIM: OnceLock<u32> = OnceLock::new();

pub(crate) fn tail_mip_max_dim() -> u32 {
    *TAIL_MIP_DIM.get_or_init(|| {
        std::env::var("IW4L_TAIL_MIP_DIM")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(128)
    })
}

fn encode_cache(mips: &DecodedMips, file: &mut std::fs::File) -> std::io::Result<()> {
    let mut out = Vec::with_capacity(28 + 4 * mips.level_sizes().len());
    out.extend_from_slice(MIP_MAGIC);
    out.extend_from_slice(&MIP_CACHE_FORMAT.to_le_bytes());
    out.extend_from_slice(&mips.layout().width.to_le_bytes());
    out.extend_from_slice(&mips.layout().height.to_le_bytes());
    out.push(match mips.layout().storage {
        MipStorage::R32Float => 6,
        MipStorage::Rgba8 => 0,
        MipStorage::Bc1 => 1,
        MipStorage::Bc2 => 2,
        MipStorage::Bc3 => 3,
        MipStorage::Bc5 => 5,
    });
    out.extend_from_slice(&[0, 0, 0]);
    out.extend_from_slice(&(mips.level_sizes().len() as u32).to_le_bytes());
    for &size in mips.level_sizes() {
        out.extend_from_slice(&size.to_le_bytes());
    }
    file.write_all(&out)?;
    file.write_all(mips.payload())
}

fn decode_storage(byte: u8) -> Option<MipStorage> {
    match byte {
        6 => Some(MipStorage::R32Float),
        0 => Some(MipStorage::Rgba8),
        1 => Some(MipStorage::Bc1),
        2 => Some(MipStorage::Bc2),
        3 => Some(MipStorage::Bc3),
        5 => Some(MipStorage::Bc5),
        _ => None,
    }
}

fn decode_mapped_mips(bytes: MappedCache, max_dim: u32, key: &str) -> Option<DecodedMips> {
    if bytes.len() < 28 || &bytes[..8] != MIP_MAGIC {
        return None;
    }
    let word = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if word(8)? != MIP_CACHE_FORMAT {
        return None;
    }
    let width = word(12)?;
    let height = word(16)?;
    let storage = decode_storage(bytes[20])?;
    let count = word(24)? as usize;
    if count == 0 || count > 32 || count > bytes.len().saturating_sub(28) / 4 {
        return None;
    }
    let sizes = (0..count).map(|i| word(28 + 4 * i)).collect::<Option<Vec<_>>>()?;
    let start_level = if max_dim == 0 || width <= max_dim && height <= max_dim || count <= 1 {
        0
    } else {
        (0..count).find(|&lvl| (width >> lvl).max(1) <= max_dim && (height >> lvl).max(1) <= max_dim)
            .unwrap_or(count - 1)
    };
    let payload_offset = 28 + 4 * count;
    let skip = sizes[..start_level].iter().try_fold(0usize, |n, &s| n.checked_add(s as usize))?;
    let offset = payload_offset.checked_add(skip)?;
    let packed = crate::SharedTexels::from_mapped(bytes, offset)?;
    let mut mips = DecodedMips::from_packed(
        (width >> start_level).max(1), (height >> start_level).max(1),
        storage, packed, sizes[start_level..].to_vec(),
    )?;
    if start_level > 0 {
        mips.set_high_mip_cache_key(Arc::from(key));
    }
    Some(mips)
}

const COOKED_TAIL_DIM: u32 = 128;

fn record_cooked_tail(key: &str, full: &MappedCache) {
    if !asset_transport::iwpack::recording() {
        return;
    }
    let Some(tail) = decode_mapped_mips(full.clone(), COOKED_TAIL_DIM, key) else {
        return;
    };
    if tail.high_mip_cache_key().is_none() {
        return;
    }
    if MappedCache::open("mip_tail", key).is_some() {
        return;
    }
    let _flight = crate::cache_flight("mip_tail", key);
    if MappedCache::open("mip_tail", key).is_none()
        && let Err(error) = asset_transport::cache_put_with("mip_tail", key, |file| encode_cache(&tail, file))
    {
        diag::warn!(Zone, "mip tail store {key}: {error}");
    }
}

fn read_cached_mips_tail(key: &str, max_dim: u32) -> Option<DecodedMips> {
    if max_dim == COOKED_TAIL_DIM && asset_transport::iwpack::selected_contains("mip_tail", key) {
        let mut mips = decode_mapped_mips(MappedCache::open("mip_tail", key)?, 0, key)?;
        mips.set_high_mip_cache_key(Arc::from(key));
        return Some(mips);
    }
    let bytes = MappedCache::open("mips", key)?;
    record_cooked_tail(key, &bytes);
    decode_mapped_mips(bytes, max_dim, key)
}

pub(crate) fn load_full_mips_by_key(key: &str) -> Option<DecodedMips> {
    decode_mapped_mips(MappedCache::open("mips", key)?, 0, key)
}

fn mip_cache_key(crc: u32, size: u64, entry: &str) -> String {
    format!(
        "{MIP_CACHE_FORMAT:08x}-{crc:08x}-{size:x}-{:016x}",
        crate::fnv1a64(entry.as_bytes())
    )
}

pub(super) fn try_load_cached_mips(candidate: &asset_transport::IwdFile) -> Option<DecodedMips> {
    let key = mip_cache_key(candidate.crc32(), candidate.size(), candidate.entry());
    read_cached_mips_tail(&key, tail_mip_max_dim())
}

pub(super) fn load_or_decode_mips(
    candidate: &asset_transport::IwdFile,
) -> Result<DecodedMips, String> {
    let key = mip_cache_key(candidate.crc32(), candidate.size(), candidate.entry());
    let max_dim = tail_mip_max_dim();
    if let Some(mips) = read_cached_mips_tail(&key, max_dim) {
        return Ok(mips);
    }

    let _flight = crate::cache_flight("mips", &key);
    if let Some(mips) = read_cached_mips_tail(&key, max_dim) {
        return Ok(mips);
    }
    let bytes = candidate.read()?;
    let mips = decode_iwi_mips(&bytes)?;
    let stored_ok = match asset_transport::cache_put_with("mips", &key, |file| encode_cache(&mips, file)) {
        Ok(()) => true,
        Err(error) => {
            diag::warn!(Zone, "mip cache store {key}: {error}");
            false
        }
    };
    if stored_ok && max_dim > 0 {
        Ok(read_cached_mips_tail(&key, max_dim)
            .unwrap_or_else(|| mips.slice_tail(max_dim, Arc::from(key))))
    } else {
        Ok(mips)
    }
}
