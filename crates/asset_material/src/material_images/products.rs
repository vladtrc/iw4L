use super::decode::{
    DecodedCubemap, DecodedMips, MipStorage, decode_iwi_cubemap, decode_iwi_mips,
    decode_iwi_mips_with,
};
use asset_iw4::{IWI_V8_HEADER_LEN, IwiHeader};
use asset_transport::cooked_bundle::MappedCache;
use std::io::Write;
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
    let sizes = (0..count)
        .map(|i| word(28 + 4 * i))
        .collect::<Option<Vec<_>>>()?;
    let start_level = if max_dim == 0 || width <= max_dim && height <= max_dim || count <= 1 {
        0
    } else {
        (0..count)
            .find(|&lvl| (width >> lvl).max(1) <= max_dim && (height >> lvl).max(1) <= max_dim)
            .unwrap_or(count - 1)
    };
    let payload_offset = 28 + 4 * count;
    let skip = sizes[..start_level]
        .iter()
        .try_fold(0usize, |n, &s| n.checked_add(s as usize))?;
    let offset = payload_offset.checked_add(skip)?;
    let packed = crate::SharedTexels::from_mapped(bytes, offset)?;
    let mut mips = DecodedMips::from_packed(
        (width >> start_level).max(1),
        (height >> start_level).max(1),
        storage,
        packed,
        sizes[start_level..].to_vec(),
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
    if MappedCache::open_optional("mip_tail", key).is_some() {
        return;
    }
    let _flight = crate::cache_flight("mip_tail", key);
    if MappedCache::open_optional("mip_tail", key).is_none()
        && let Err(error) =
            asset_transport::cache_put_with("mip_tail", key, |file| encode_cache(&tail, file))
    {
        diag::warn!(Zone, "mip tail store {key}: {error}");
    }
}

fn read_tail_product(key: &str) -> Option<DecodedMips> {
    let mut mips = decode_mapped_mips(MappedCache::open_optional("mip_tail", key)?, 0, key)?;
    mips.set_high_mip_cache_key(Arc::from(key));
    Some(mips)
}

pub(super) fn read_cached_mips_tail(key: &str, max_dim: u32) -> Option<DecodedMips> {
    // Only trust `mip_tail` directly when reading from an immutable iwpack that
    // also contains the full `mips` chain. In loose-cache mode, cache sweeping
    // can evict `mips/<key>` while leaving an older/newer `mip_tail/<key>`
    // behind, which would leave `high_mip_cache_key` dangling and skip IWD
    // re-decode.
    if max_dim == COOKED_TAIL_DIM
        && asset_transport::iwpack::selected_pack_active()
        && asset_transport::iwpack::selected_contains("mips", key)
        && let Some(tail) = read_tail_product(key)
    {
        return Some(tail);
    }
    let bytes = MappedCache::open_optional("mips", key)?;
    // A streamed texture depends on both the tail and full chain. During
    // cooking, record the full chain before choosing the tail mapping so
    // serialized snapshot ranges remain small and promotion is still possible.
    record_cooked_tail(key, &bytes);
    if max_dim == COOKED_TAIL_DIM
        && asset_transport::iwpack::recording()
        && let Some(tail) = read_tail_product(key)
    {
        return Some(tail);
    }
    decode_mapped_mips(bytes, max_dim, key)
}

pub(super) fn load_or_decode_native_mips(
    key: &str,
    tail_stream: bool,
    read_bytes: impl FnOnce() -> Result<Vec<u8>, String>,
) -> Result<DecodedMips, String> {
    let max_dim = if tail_stream { tail_mip_max_dim() } else { 0 };
    if let Some(mips) = read_cached_mips_tail(key, max_dim) {
        return Ok(mips);
    }
    let _flight = crate::cache_flight("mips", key);
    if let Some(mips) = read_cached_mips_tail(key, max_dim) {
        return Ok(mips);
    }
    let bytes = read_bytes()?;
    let mips = decode_iwi_mips_with(&bytes, true)?;
    let stored_ok =
        match asset_transport::cache_put_with("mips", key, |file| encode_cache(&mips, file)) {
            Ok(()) => true,
            Err(error) => {
                diag::warn!(Zone, "mip cache store {key}: {error}");
                false
            }
        };
    if stored_ok {
        Ok(read_cached_mips_tail(key, max_dim).unwrap_or_else(|| {
            if max_dim > 0 {
                mips.slice_tail(max_dim, Arc::from(key))
            } else {
                mips
            }
        }))
    } else {
        Ok(mips)
    }
}

pub(super) fn load_or_derive_opaque_mips(
    source_key: &str,
    transform: impl FnOnce(&mut [u8]),
) -> Option<DecodedMips> {
    let opaque_key = format!("{source_key}-opaque");
    let max_dim = tail_mip_max_dim();
    if let Some(mips) = read_cached_mips_tail(&opaque_key, max_dim) {
        return Some(mips);
    }
    let _flight = crate::cache_flight("mips", &opaque_key);
    if let Some(mips) = read_cached_mips_tail(&opaque_key, max_dim) {
        return Some(mips);
    }
    let mut full = load_full_mips_by_key(source_key)?;
    transform(full.payload_mut());
    if let Err(error) =
        asset_transport::cache_put_with("mips", &opaque_key, |file| encode_cache(&full, file))
    {
        diag::warn!(Zone, "mip cache store {opaque_key}: {error}");
        return None;
    }
    read_cached_mips_tail(&opaque_key, max_dim)
}

pub(crate) fn load_full_mips_by_key(key: &str) -> Option<DecodedMips> {
    decode_mapped_mips(MappedCache::open_optional("mips", key)?, 0, key)
}

fn mip_cache_key(crc: u32, size: u64, entry: &str) -> String {
    format!(
        "{MIP_CACHE_FORMAT:08x}-{crc:08x}-{size:x}-{:016x}",
        crate::fnv1a64(entry.as_bytes())
    )
}

fn try_load_cached_mips(candidate: &asset_transport::IwdFile) -> Option<DecodedMips> {
    let key = mip_cache_key(candidate.crc32(), candidate.size(), candidate.entry());
    read_cached_mips_tail(&key, tail_mip_max_dim())
}

fn cached_rejection(key: &str) -> Option<String> {
    let bytes = MappedCache::open_optional("mip_reject", key)?;
    Some(std::str::from_utf8(&bytes).ok()?.to_owned())
}

fn load_or_decode_mips(
    candidate: &asset_transport::IwdFile,
    max_dim: u32,
) -> Result<DecodedMips, String> {
    let key = mip_cache_key(candidate.crc32(), candidate.size(), candidate.entry());
    let cached = || {
        read_cached_mips_tail(&key, max_dim)
            .map(Ok)
            .or_else(|| cached_rejection(&key).map(Err))
    };
    if let Some(result) = cached() {
        return result;
    }
    let _flight = crate::cache_flight("mips", &key);
    if let Some(result) = cached() {
        return result;
    }

    // Raw archive bytes belong to the cooker only. Recording the decoded
    // result (including a deterministic codec rejection) is sufficient.
    let bytes = candidate.read_source(None)?;
    let mips = match decode_iwi_mips(&bytes) {
        Ok(mips) => mips,
        Err(error) => {
            if let Err(store_error) =
                asset_transport::cache_put("mip_reject", &key, error.as_bytes())
            {
                diag::warn!(Zone, "mip rejection store {key}: {store_error}");
            }
            return Err(error);
        }
    };
    let stored_ok =
        match asset_transport::cache_put_with("mips", &key, |file| encode_cache(&mips, file)) {
            Ok(()) => true,
            Err(error) => {
                diag::warn!(Zone, "mip cache store {key}: {error}");
                false
            }
        };
    if stored_ok {
        Ok(read_cached_mips_tail(&key, max_dim)
            .unwrap_or_else(|| mips.slice_tail(max_dim, Arc::from(key))))
    } else {
        Ok(mips)
    }
}

// Cubemap detection is part of cooking, including a non-cube result.
// A forced cube (map_type 5) historically ignores the IWI skybox bit, so it
// has a distinct key from classification using the authored header flag.
const CUBE_MAGIC: &[u8; 8] = b"IWL1CUBE";
const CUBE_FORMAT: u32 = 1;

enum CubeOutcome {
    NotCube,
    Ready(DecodedCubemap),
    Rejected(String),
}

fn cached_cube(key: &str) -> Option<CubeOutcome> {
    let bytes = MappedCache::open_optional("cubemap", key)?;
    if bytes.get(..8)? != CUBE_MAGIC {
        return None;
    }
    let kind = u32::from_le_bytes(bytes.get(8..12)?.try_into().ok()?);
    let size = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?);
    match kind {
        0 if size == 0 && bytes.len() == 16 => Some(CubeOutcome::NotCube),
        1 if size != 0 => {
            let expected = (size as usize)
                .checked_mul(size as usize)?
                .checked_mul(24)?;
            if bytes.len().checked_sub(16)? != expected {
                return None;
            }
            Some(CubeOutcome::Ready(DecodedCubemap {
                size,
                texels: crate::SharedTexels::from_mapped(bytes, 16)?,
            }))
        }
        2 if size == 0 => Some(CubeOutcome::Rejected(
            std::str::from_utf8(bytes.get(16..)?).ok()?.to_owned(),
        )),
        _ => None,
    }
}

fn encode_cube(outcome: &CubeOutcome, file: &mut std::fs::File) -> std::io::Result<()> {
    let (kind, size, payload): (u32, u32, &[u8]) = match outcome {
        CubeOutcome::NotCube => (0, 0, &[]),
        CubeOutcome::Ready(cube) => (1, cube.size, &cube.texels),
        CubeOutcome::Rejected(error) => (2, 0, error.as_bytes()),
    };
    file.write_all(CUBE_MAGIC)?;
    file.write_all(&kind.to_le_bytes())?;
    file.write_all(&size.to_le_bytes())?;
    file.write_all(payload)
}

fn load_or_decode_cube(
    candidate: &asset_transport::IwdFile,
    forced: bool,
) -> Result<CubeOutcome, String> {
    let key = format!(
        "{CUBE_FORMAT:08x}-{:08x}-{:x}-{:016x}-{}",
        candidate.crc32(),
        candidate.size(),
        crate::fnv1a64(candidate.entry().as_bytes()),
        u8::from(forced),
    );
    if let Some(outcome) = cached_cube(&key) {
        return Ok(outcome);
    }
    let _flight = crate::cache_flight("cubemap", &key);
    if let Some(outcome) = cached_cube(&key) {
        return Ok(outcome);
    }
    let cube = forced || {
        let header = candidate.read_source(Some(IWI_V8_HEADER_LEN))?;
        IwiHeader::parse(&header).is_ok_and(|header| header.is_skybox())
    };
    // Transient I/O errors are not cooked as permanent format rejections.
    let outcome = if cube {
        match decode_iwi_cubemap(&candidate.read_source(None)?) {
            Ok(cube) => CubeOutcome::Ready(cube),
            Err(error) => CubeOutcome::Rejected(error),
        }
    } else {
        CubeOutcome::NotCube
    };
    match asset_transport::cache_put_with("cubemap", &key, |file| encode_cube(&outcome, file)) {
        Ok(()) => Ok(cached_cube(&key).unwrap_or(outcome)),
        Err(error) => {
            diag::warn!(Zone, "cubemap store {key}: {error}");
            Ok(outcome)
        }
    }
}

// Candidate order is archive precedence. All consumers (catalog, UI and
// queued plans) resolve through the same cooked product readers.
pub(super) fn cached_2d(index: &asset_transport::IwdIndex, name: &str) -> Option<DecodedMips> {
    index
        .image_candidates(name)?
        .find_map(|candidate| try_load_cached_mips(&candidate))
}

pub(super) fn decode_2d(
    index: &asset_transport::IwdIndex,
    name: &str,
    max_dim: u32,
) -> Option<Result<DecodedMips, String>> {
    let mut first_error = None;
    for candidate in index.image_candidates(name)? {
        match load_or_decode_mips(&candidate, max_dim) {
            Ok(image) => return Some(Ok(image)),
            Err(error) if first_error.is_none() => first_error = Some(error),
            Err(_) => {}
        }
    }
    Some(Err(
        first_error.unwrap_or_else(|| "empty IWD candidate list".into())
    ))
}

pub(super) fn decode_cube_if_skybox(
    index: &asset_transport::IwdIndex,
    name: &str,
    map_type: u8,
) -> Option<Result<DecodedCubemap, String>> {
    let mut saw_skybox = false;
    let mut first_error = None;
    for candidate in index.image_candidates(name)? {
        match load_or_decode_cube(&candidate, map_type == 5) {
            Ok(CubeOutcome::Ready(cube)) => return Some(Ok(cube)),
            Ok(CubeOutcome::NotCube) => {}
            Ok(CubeOutcome::Rejected(error)) => {
                saw_skybox = true;
                first_error.get_or_insert(error);
            }
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    saw_skybox.then(|| Err(first_error.unwrap_or_else(|| "empty IWD candidate list".into())))
}
