use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use asset_core::FamilyId;
pub use fastfile_iw4::Iw4WireFormat;
use fastfile_iw4::{
    FileHeaderError as Iw4HeaderError, MAGIC_AUTH_HEADER, MAX_XFILE_COUNT, Signing as Iw4Signing,
    ZoneHeader, ZoneStream, parse_file_header as parse_iw4_header, parse_zone_header,
};
use fastfile_iw4::{WireAssetTable, WireTableError, read_wire_asset_table};

const AUTHED_CHUNK_SIZE: usize = 0x2000;

const AUTHED_CHUNKS_PER_GROUP: usize = 256;

#[derive(Debug)]
pub enum ZoneOpenError {
    Io(std::io::Error),
    Iw4Header(Iw4HeaderError),
    Family {
        family: FamilyId,
        message: String,
    },
    DecoderUnavailable {
        family: FamilyId,
    },
    UnsupportedVersion {
        got: u32,
    },

    BadAuthHeader,
    Inflate(String),

    Truncated,
    Iw4WireLayout {
        x86: WireTableError,
        x64: WireTableError,
    },
    AmbiguousIw4WireLayout,
    AtPath {
        path: std::path::PathBuf,
        source: Box<ZoneOpenError>,
    },

    WrongGame {
        expected: FamilyId,
        got: FamilyId,
    },
}

impl std::fmt::Display for ZoneOpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ZoneOpenError::Io(e) => write!(f, "reading zone: {e}"),
            ZoneOpenError::Iw4Header(e) => write!(f, "bad IW4 fastfile header: {e:?}"),
            ZoneOpenError::Family { family, message } => {
                write!(f, "{} zone: {message}", family.as_str())
            }
            ZoneOpenError::DecoderUnavailable { family } => {
                write!(f, "no zone decoder for {}", family.as_str())
            }
            ZoneOpenError::UnsupportedVersion { got } => {
                write!(
                    f,
                    "unsupported fastfile version {got:#x} for the registered families"
                )
            }
            ZoneOpenError::BadAuthHeader => {
                write!(f, "signed zone without a valid {} auth header", {
                    std::str::from_utf8(MAGIC_AUTH_HEADER).unwrap_or("auth")
                })
            }
            ZoneOpenError::Inflate(e) => write!(f, "inflate failed: {e}"),
            ZoneOpenError::Truncated => write!(f, "inflated zone is shorter than its XFile header"),
            ZoneOpenError::Iw4WireLayout { x86, x64 } => write!(
                f,
                "invalid IW4 asset table: x86 candidate {x86:?}; x64 candidate {x64:?}"
            ),
            ZoneOpenError::AmbiguousIw4WireLayout => write!(
                f,
                "ambiguous IW4 asset table: both x86 and x64 layouts validate"
            ),
            ZoneOpenError::AtPath { path, source } => write!(f, "{}: {source}", path.display()),
            ZoneOpenError::WrongGame { expected, got } => {
                write!(f, "zone game mismatch: expected {expected:?}, got {got:?}")
            }
        }
    }
}

impl std::error::Error for ZoneOpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            Self::AtPath { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Inflated source bytes. A warm vault read borrows the immutable cache
/// inode; a cold decode shares its allocation with the asynchronous writer.
#[derive(Clone)]
pub struct ZoneBytes(ZoneBacking);

#[derive(Clone)]
enum ZoneBacking {
    Owned(Arc<Vec<u8>>),
    Mapped {
        map: crate::cooked_bundle::MappedCache,
        range: std::ops::Range<usize>,
    },
}

impl From<Vec<u8>> for ZoneBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(ZoneBacking::Owned(Arc::new(bytes)))
    }
}

impl std::ops::Deref for ZoneBytes {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.0 {
            ZoneBacking::Owned(bytes) => bytes.as_slice(),
            ZoneBacking::Mapped { map, range } => &map[range.clone()],
        }
    }
}

impl ZoneBytes {
    pub fn as_slice(&self) -> &[u8] {
        self
    }
}

pub struct ZoneImage {
    pub game: FamilyId,
    pub version: u32,
    pub bytes: ZoneBytes,

    pub iw4_wire_format: Option<Iw4WireFormat>,
}

impl ZoneImage {
    pub fn runtime_profile(&self) -> Result<asset_core::RuntimeProfile, String> {
        if self.game != FamilyId::IW4 {
            return Ok(asset_core::RuntimeProfile::Multiplayer);
        }
        let table = self.iw4_table().map_err(|error| error.to_string())?;
        iw4_runtime_profile(table.kinds())
    }

    pub fn iw4_table(&self) -> Result<WireAssetTable<'_>, ZoneOpenError> {
        if self.game != FamilyId::IW4 {
            return Err(ZoneOpenError::WrongGame {
                expected: FamilyId::IW4,
                got: self.game,
            });
        }
        select_iw4_table(&self.bytes)
    }

    pub fn header(&self) -> Result<ZoneHeader, ZoneOpenError> {
        match self.game {
            FamilyId::IW4 => {
                self.iw4_table()?;
                parse_zone_header(&self.bytes).map_err(|_| ZoneOpenError::Truncated)
            }
            other => Err(ZoneOpenError::WrongGame {
                expected: FamilyId::IW4,
                got: other,
            }),
        }
    }
}

pub fn open_zone_shared(path: impl AsRef<Path>) -> Result<Arc<ZoneImage>, ZoneOpenError> {
    let path = path.as_ref();
    let Some(key) = source_key(path) else {
        return open_zone(path).map(Arc::new);
    };
    if let Some(image) = shared_live(&key) {

        return Ok(image);
    }
    let flight = flight_for(&key);
    let _held = flight
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if let Some(image) = shared_live(&key) {

        return Ok(image);
    }
    let image = Arc::new(open_zone(path)?);
    shared_map()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(key, Arc::downgrade(&image));

    Ok(image)
}


type ZoneSourceKey = (std::path::PathBuf, u64);

fn source_key(path: &Path) -> Option<ZoneSourceKey> {
    std::fs::metadata(path).ok()?;
    Some((path.to_owned(), crate::iwd::file_revision(path)))
}

fn shared_map() -> &'static Mutex<HashMap<ZoneSourceKey, Weak<ZoneImage>>> {
    static SHARED: OnceLock<Mutex<HashMap<ZoneSourceKey, Weak<ZoneImage>>>> = OnceLock::new();
    SHARED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn shared_live(key: &ZoneSourceKey) -> Option<Arc<ZoneImage>> {
    let mut map = shared_map()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match map.get(key).and_then(Weak::upgrade) {
        Some(image) => Some(image),
        None => {
            map.remove(key);
            None
        }
    }
}

fn flight_for(key: &ZoneSourceKey) -> Arc<Mutex<()>> {
    static FLIGHTS: OnceLock<Mutex<HashMap<ZoneSourceKey, Arc<Mutex<()>>>>> = OnceLock::new();
    let flights = FLIGHTS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut flights = flights
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    Arc::clone(flights.entry(key.clone()).or_default())
}

const ZONE_VAULT_MAGIC_V1: &[u8; 8] = b"IWLZV1\0\0";
const ZONE_VAULT_MAGIC_V2: &[u8; 8] = b"IWLZV2\0\0";

fn zone_vault_key(path: &Path) -> Option<String> {
    let rev = crate::iwd::file_revision(path);
    if rev == 0 {
        return None;
    }
    let path_str = path.to_string_lossy();
    let mut hash = crate::fnv1a64(ZONE_VAULT_MAGIC_V2);
    hash = crate::fnv1a64_more(hash, path_str.as_bytes());
    hash = crate::fnv1a64_more(hash, &rev.to_le_bytes());
    Some(format!("{hash:016x}"))
}

fn decode_zone_vault(data: crate::cooked_bundle::MappedCache) -> Option<ZoneImage> {
    // V2 trailer format: [zone bytes...][family_bytes][version:4][wire_tag:1][family_len:1][magic:8]
    // Allows O(1) `truncate` with zero `memmove` of 100+ MiB inflated zones.
    if data.len() >= 14 && &data[data.len() - 8..] == ZONE_VAULT_MAGIC_V2 {
        let len = data.len();
        let family_len = usize::from(data[len - 9]);
        let trailer_len = 14 + family_len;
        if len < trailer_len {
            return None;
        }
        let payload_len = len - trailer_len;
        let wire_tag = data[len - 10];
        let iw4_wire_format = match wire_tag {
            0 => None,
            1 => Some(Iw4WireFormat::X86),
            2 => Some(Iw4WireFormat::X64),
            _ => return None,
        };
        let version = u32::from_le_bytes(data[len - 14..len - 10].try_into().ok()?);
        let family_str = std::str::from_utf8(&data[payload_len..payload_len + family_len]).ok()?;
        let game = FamilyId::parse(family_str)?;
        return Some(ZoneImage {
            game,
            version,
            bytes: ZoneBytes(ZoneBacking::Mapped { map: data, range: 0..payload_len }),
            iw4_wire_format,
        });
    }
    // V1 header fallback
    if data.len() < 14 || &data[..8] != ZONE_VAULT_MAGIC_V1 {
        return None;
    }
    let family_len = usize::from(data[8]);
    let header_len = 14 + family_len;
    if data.len() < header_len {
        return None;
    }
    let iw4_wire_format = match data[9] {
        0 => None,
        1 => Some(Iw4WireFormat::X86),
        2 => Some(Iw4WireFormat::X64),
        _ => return None,
    };
    let version = u32::from_le_bytes(data[10..14].try_into().ok()?);
    let family_str = std::str::from_utf8(&data[14..header_len]).ok()?;
    let game = FamilyId::parse(family_str)?;
    let end = data.len();
    Some(ZoneImage {
        game,
        version,
        bytes: ZoneBytes(ZoneBacking::Mapped { map: data, range: header_len..end }),
        iw4_wire_format,
    })
}

fn persist_zone_vault_async(key: String, image: &ZoneImage) {
    let family_bytes = image.game.as_str().as_bytes();
    let Ok(family_len) = u8::try_from(family_bytes.len()) else {
        return;
    };
    let wire_tag = match image.iw4_wire_format {
        None => 0u8,
        Some(Iw4WireFormat::X86) => 1u8,
        Some(Iw4WireFormat::X64) => 2u8,
    };
    let bytes = image.bytes.clone();
    let mut trailer = Vec::with_capacity(family_bytes.len() + 14);
    trailer.extend_from_slice(family_bytes);
    trailer.extend_from_slice(&image.version.to_le_bytes());
    trailer.push(wire_tag);
    trailer.push(family_len);
    trailer.extend_from_slice(ZONE_VAULT_MAGIC_V2);
    let _ = std::thread::Builder::new()
        .name("zone-vault-put".into())
        .spawn(move || {
            use std::io::Write;
            let _ = crate::cache_put_with("zone_vault", &key, |file| {
                file.write_all(&bytes)?;
                file.write_all(&trailer)
            });
        });
}

pub fn open_zone(path: impl AsRef<Path>) -> Result<ZoneImage, ZoneOpenError> {
    let path = path.as_ref();
    let vault_key = zone_vault_key(path);
    if let Some(key) = &vault_key
        && let Some(cached) = crate::cooked_bundle::MappedCache::open("zone_vault", key)
        && let Some(image) = decode_zone_vault(cached)
    {
        return Ok(image);
    }
    let result = std::fs::read(path)
        .map_err(ZoneOpenError::Io)
        .and_then(|bytes| parse_zone_image(&bytes));
    let image = result.map_err(|source| ZoneOpenError::AtPath {
        path: path.to_owned(),
        source: Box::new(source),
    })?;
    if let Some(key) = vault_key {
        persist_zone_vault_async(key, &image);
    }
    Ok(image)
}

fn select_iw4_table(image: &[u8]) -> Result<WireAssetTable<'_>, ZoneOpenError> {
    match (
        read_wire_asset_table(image, Iw4WireFormat::X86),
        read_wire_asset_table(image, Iw4WireFormat::X64),
    ) {
        (Ok(table), Err(_)) | (Err(_), Ok(table)) => Ok(table),
        (Ok(_), Ok(_)) => Err(ZoneOpenError::AmbiguousIw4WireLayout),
        (Err(x86), Err(x64)) => Err(ZoneOpenError::Iw4WireLayout { x86, x64 }),
    }
}

pub type ZoneDecoder = fn(&[u8]) -> Result<ZoneImage, ZoneOpenError>;

#[derive(Default)]
pub struct ZoneDecoders(std::collections::BTreeMap<FamilyId, ZoneDecoder>);
impl ZoneDecoders {
    pub fn register(&mut self, family: FamilyId, decoder: ZoneDecoder) {
        assert!(!self.0.contains_key(&family), "duplicate zone decoder");
        self.0.insert(family, decoder);
    }
}
static DECODERS: OnceLock<ZoneDecoders> = OnceLock::new();
pub fn install_zone_decoders(decoders: ZoneDecoders) -> Result<(), &'static str> {
    DECODERS
        .set(decoders)
        .map_err(|_| "zone decoders already installed")
}

pub fn parse_zone_image(bytes: &[u8]) -> Result<ZoneImage, ZoneOpenError> {
    if bytes.len() < 12 {
        return Err(ZoneOpenError::Truncated);
    }
    let version = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let family = asset_core::families()
        .iter()
        .find(|family| family.accepts_zone_header(&bytes[..12]))
        .ok_or(ZoneOpenError::UnsupportedVersion { got: version })?;
    let decoder = DECODERS
        .get()
        .and_then(|decoders| decoders.0.get(&family.id()))
        .ok_or(ZoneOpenError::DecoderUnavailable {
            family: family.id(),
        })?;
    let image = decoder(bytes)?;
    if image.game != family.id() || image.version != version {
        return Err(ZoneOpenError::Family {
            family: family.id(),
            message: "decoder returned a different family or version".to_owned(),
        });
    }
    Ok(image)
}

pub fn inflate_zone(bytes: &[u8]) -> Result<Vec<u8>, ZoneOpenError> {
    let mut decoder = flate2::Decompress::new(true);
    let mut out = Vec::with_capacity(bytes.len());
    loop {
        out.reserve((out.len() / 2).max(1024 * 1024));
        let before = (decoder.total_in(), decoder.total_out());
        let status = decoder
            .decompress_vec(
                &bytes[decoder.total_in() as usize..],
                &mut out,
                flate2::FlushDecompress::None,
            )
            .map_err(|e| ZoneOpenError::Inflate(e.to_string()))?;
        if status == flate2::Status::StreamEnd {
            return Ok(out);
        }
        if before == (decoder.total_in(), decoder.total_out()) {
            return Err(ZoneOpenError::Inflate("truncated zlib stream".into()));
        }
    }
}

pub fn parse_iw4_zone_image(bytes: &[u8]) -> Result<ZoneImage, ZoneOpenError> {
    let header = parse_iw4_header(bytes).map_err(ZoneOpenError::Iw4Header)?;
    let body = &bytes[fastfile_iw4::FILE_PREAMBLE_LEN..];

    let compressed: Cow<'_, [u8]> = match header.signing {
        Iw4Signing::Unsigned => Cow::Borrowed(body),
        Iw4Signing::Signed => Cow::Owned(dechunk_authed(body)?),
    };

    let image = inflate_zone(&compressed)?;

    if image.len() < fastfile_iw4::XFILE_HEADER_LEN {
        return Err(ZoneOpenError::Truncated);
    }

    let iw4_wire_format = Some(select_iw4_table(&image)?.format());
    Ok(ZoneImage {
        game: FamilyId::IW4,
        version: header.version,
        bytes: image.into(),
        iw4_wire_format,
    })
}

pub fn dechunk_authed(body: &[u8]) -> Result<Vec<u8>, ZoneOpenError> {
    if body.len() < 8 || &body[0..8] != MAGIC_AUTH_HEADER {
        return Err(ZoneOpenError::BadAuthHeader);
    }

    let mut pos = AUTHED_CHUNK_SIZE;
    let mut out = Vec::with_capacity(body.len());
    let mut chunk_in_group = 0usize;

    while pos < body.len() {
        let end = (pos + AUTHED_CHUNK_SIZE).min(body.len());

        if chunk_in_group != 0 {
            out.extend_from_slice(&body[pos..end]);
        }
        pos = end;
        chunk_in_group = (chunk_in_group + 1) % (AUTHED_CHUNKS_PER_GROUP + 1);
    }

    Ok(out)
}

pub struct ZoneMemory {
    blocks: [Vec<u8>; MAX_XFILE_COUNT],
    insert_map: Vec<u8>,
}

pub fn xfile_arena_row(
    label: &str,
    block_size: &[u32],
    temp: usize,
    virtual_block: usize,
) -> String {
    let bytes: u64 = block_size.iter().copied().map(u64::from).sum();
    let temp_b = block_size.get(temp).copied().unwrap_or(0);
    let virt_b = block_size.get(virtual_block).copied().unwrap_or(0);
    format!(
        "{label}: bytes={bytes} ({:.1}MiB) temp={temp_b} virtual={virt_b}",
        bytes as f64 / (1024.0 * 1024.0),
    )
}

impl ZoneMemory {
    pub fn for_header(header: &ZoneHeader) -> ZoneMemory {
        let blocks = std::array::from_fn(|i| vec![0u8; header.block_size[i] as usize]);
        let insert_map = vec![0u8; ZoneStream::insert_map_len(header)];
        ZoneMemory { blocks, insert_map }
    }

    pub fn total_bytes(&self) -> usize {
        self.blocks.iter().map(|b| b.len()).sum()
    }

    pub fn stream<'a>(
        &'a mut self,
        image: &'a [u8],
    ) -> Result<ZoneStream<'a>, fastfile_iw4::ZoneError> {
        let [b0, b1, b2, b3, b4, b5, b6, b7] = &mut self.blocks;
        let blocks: [&mut [u8]; MAX_XFILE_COUNT] = [
            b0.as_mut_slice(),
            b1.as_mut_slice(),
            b2.as_mut_slice(),
            b3.as_mut_slice(),
            b4.as_mut_slice(),
            b5.as_mut_slice(),
            b6.as_mut_slice(),
            b7.as_mut_slice(),
        ];
        ZoneStream::new(image, blocks, &mut self.insert_map)
    }
}

fn iw4_runtime_profile(
    kinds: impl IntoIterator<Item = fastfile_iw4::AssetType>,
) -> Result<asset_core::RuntimeProfile, String> {
    use fastfile_iw4::AssetType::*;
    let (mut sp, mut mp) = (false, false);
    for kind in kinds {
        sp |= matches!(kind, ClipMapSp | GameWorldSp);
        mp |= matches!(kind, ClipMapMp | GameWorldMp);
    }
    match (sp, mp) {
        (true, true) => Err("IW4 map mixes single-player and multiplayer world assets".into()),
        (true, false) => Ok(asset_core::RuntimeProfile::Campaign),
        _ => Ok(asset_core::RuntimeProfile::Multiplayer),
    }
}


#[cfg(test)]
mod zone_vault_tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn mapped_vault_payloads_keep_v1_and_v2_layouts() {
        struct TestFormat;
        impl asset_core::ZoneFormat for TestFormat {
            fn id(&self) -> FamilyId { FamilyId::IW4 }
            fn zone_version(&self) -> u32 { 123 }
            fn accepts_zone_header(&self, _: &[u8]) -> bool { false }
            fn anchor_zone(&self) -> &'static str { "" }
            fn localized_zones(&self, _: &str) -> Vec<String> { Vec::new() }
        }
        let mut families = asset_core::FamilyRegistry::default();
        families.register(&TestFormat);
        asset_core::install_families(families).unwrap();
        let path = std::env::temp_dir().join(format!("iwl-zone-vault-{}", std::process::id()));
        let payload = b"zone contents";
        let version = 123u32;
        for v2 in [false, true] {
            let mut bytes = Vec::new();
            if v2 {
                bytes.extend_from_slice(payload);
                bytes.extend_from_slice(b"iw4");
                bytes.extend_from_slice(&version.to_le_bytes());
                bytes.extend_from_slice(&[1, 3]);
                bytes.extend_from_slice(ZONE_VAULT_MAGIC_V2);
            } else {
                bytes.extend_from_slice(ZONE_VAULT_MAGIC_V1);
                bytes.extend_from_slice(&[3, 1]);
                bytes.extend_from_slice(&version.to_le_bytes());
                bytes.extend_from_slice(b"iw4");
                bytes.extend_from_slice(payload);
            }
            {
                let mut file = std::fs::File::create(&path).unwrap();
                file.write_all(&bytes).unwrap();
            }
            let map = crate::cooked_bundle::MappedCache::from_file(&std::fs::File::open(&path).unwrap()).unwrap();
            let image = decode_zone_vault(map).unwrap();
            assert_eq!(image.version, version);
            assert_eq!(image.iw4_wire_format, Some(Iw4WireFormat::X86));
            assert_eq!(&*image.bytes, payload);
            let held = image.bytes.clone();
            drop(image);
            assert_eq!(&*held, payload);
            drop(held);
        }
        std::fs::remove_file(path).unwrap();
    }
}
