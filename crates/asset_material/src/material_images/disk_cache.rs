use super::decode::{DecodedMips, MipStorage, decode_iwi_mips};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::{Arc, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

const MIP_CACHE_FORMAT: u32 = 3;
const MIP_MAGIC: &[u8; 8] = b"IWL1MIPS";
static MIP_HIT: AtomicU64 = AtomicU64::new(0);
static MIP_MISS: AtomicU64 = AtomicU64::new(0);
static MIP_IO_NS: AtomicU64 = AtomicU64::new(0);
static TAIL_MIP_DIM: OnceLock<u32> = OnceLock::new();

pub(crate) fn tail_mip_max_dim() -> u32 {
    *TAIL_MIP_DIM.get_or_init(|| {
        std::env::var("IW4L_TAIL_MIP_DIM")
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(128)
    })
}

pub fn mip_cache_cost() -> (u64, u64, f64) {
    (
        MIP_HIT.load(Ordering::Relaxed),
        MIP_MISS.load(Ordering::Relaxed),
        MIP_IO_NS.load(Ordering::Relaxed) as f64 / 1.0e6,
    )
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

fn decode_cache(bytes: Vec<u8>) -> Option<DecodedMips> {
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
    let sizes = (0..count)
        .map(|i| word(28 + 4 * i))
        .collect::<Option<Vec<_>>>()?;
    let packed = crate::SharedTexels::with_offset(bytes, 28 + 4 * count);
    DecodedMips::from_packed(width, height, storage, packed, sizes)
}

fn read_cached_mips_tail(key: &str, max_dim: u32, io_at: std::time::Instant) -> Option<DecodedMips> {
    if max_dim == 0 {
        let hit = crate::cache_get("mips", key)?;
        MIP_IO_NS.fetch_add(io_at.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let mips = decode_cache(hit)?;
        MIP_HIT.fetch_add(1, Ordering::Relaxed);
        return Some(mips);
    }
    let mut file = asset_transport::cache_open("mips", key)?;
    let mut hdr = [0u8; 28];
    file.read_exact(&mut hdr).ok()?;
    if &hdr[..8] != MIP_MAGIC {
        return None;
    }
    let word = |at: usize| u32::from_le_bytes(hdr[at..at + 4].try_into().unwrap());
    if word(8) != MIP_CACHE_FORMAT {
        return None;
    }
    let width = word(12);
    let height = word(16);
    let storage = decode_storage(hdr[20])?;
    let count = word(24) as usize;
    if count == 0 || count > 32 {
        return None;
    }
    let mut sizes_buf = vec![0u8; 4 * count];
    file.read_exact(&mut sizes_buf).ok()?;
    let sizes: Vec<u32> = (0..count)
        .map(|i| u32::from_le_bytes(sizes_buf[4 * i..4 * i + 4].try_into().unwrap()))
        .collect();

    let start_level = if width <= max_dim && height <= max_dim || count <= 1 {
        0
    } else {
        (0..count)
            .find(|&lvl| (width >> lvl).max(1) <= max_dim && (height >> lvl).max(1) <= max_dim)
            .unwrap_or(count - 1)
    };
    let skip_bytes: u64 = sizes[..start_level].iter().map(|&s| s as u64).sum();
    let tail_total: usize = sizes[start_level..]
        .iter()
        .try_fold(0usize, |acc, &s| acc.checked_add(s as usize))?;
    if skip_bytes > 0 {
        file.seek(SeekFrom::Current(skip_bytes as i64)).ok()?;
    }
    let mut tail_buf = vec![0u8; tail_total];
    file.read_exact(&mut tail_buf).ok()?;
    MIP_IO_NS.fetch_add(io_at.elapsed().as_nanos() as u64, Ordering::Relaxed);

    let tail_w = (width >> start_level).max(1);
    let tail_h = (height >> start_level).max(1);
    let mut mips = DecodedMips::from_packed(
        tail_w,
        tail_h,
        storage,
        crate::SharedTexels::from(tail_buf),
        sizes[start_level..].to_vec(),
    )?;
    if start_level > 0 {
        mips.set_high_mip_cache_key(Arc::from(key));
    }
    MIP_HIT.fetch_add(1, Ordering::Relaxed);
    Some(mips)
}

pub(crate) fn load_full_mips_by_key(key: &str) -> Option<DecodedMips> {
    let hit = crate::cache_get("mips", key)?;
    decode_cache(hit)
}

fn mip_cache_key(crc: u32, size: u64, entry: &str) -> String {
    format!(
        "{MIP_CACHE_FORMAT:08x}-{crc:08x}-{size:x}-{:016x}",
        crate::fnv1a64(entry.as_bytes())
    )
}

pub(super) fn try_load_cached_mips(candidate: &asset_transport::IwdFile) -> Option<DecodedMips> {
    let key = mip_cache_key(candidate.crc32(), candidate.size(), candidate.entry());
    let io_at = std::time::Instant::now();
    read_cached_mips_tail(&key, tail_mip_max_dim(), io_at)
}

pub(super) fn load_or_decode_mips(
    candidate: &asset_transport::IwdFile,
) -> Result<DecodedMips, String> {
    let key = mip_cache_key(candidate.crc32(), candidate.size(), candidate.entry());
    let max_dim = tail_mip_max_dim();
    let io_at = std::time::Instant::now();
    if let Some(mips) = read_cached_mips_tail(&key, max_dim, io_at) {
        return Ok(mips);
    }

    let _flight = crate::cache_flight("mips", &key);
    if let Some(mips) = read_cached_mips_tail(&key, max_dim, std::time::Instant::now()) {
        return Ok(mips);
    }
    let bytes = candidate.read()?;
    let mips = decode_iwi_mips(&bytes)?;
    let store_at = std::time::Instant::now();
    let stored_ok = match asset_transport::cache_put_with("mips", &key, |file| encode_cache(&mips, file)) {
        Ok(()) => true,
        Err(error) => {
            diag::warn!(Zone, "mip cache store {key}: {error}");
            false
        }
    };
    MIP_IO_NS.fetch_add(store_at.elapsed().as_nanos() as u64, Ordering::Relaxed);
    MIP_MISS.fetch_add(1, Ordering::Relaxed);
    if stored_ok && max_dim > 0 {
        Ok(mips.slice_tail(max_dim, Arc::from(key)))
    } else {
        Ok(mips)
    }
}
