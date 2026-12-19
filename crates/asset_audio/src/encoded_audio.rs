use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};

use asset_transport::{cooked_bundle::MappedCache, iwpack};

fn intern_owned_audio(content_id: [u8; 32], bytes: Vec<u8>) -> Arc<[u8]> {
    static INTERN: OnceLock<Mutex<HashMap<([u8; 32], usize), Weak<[u8]>>>> = OnceLock::new();
    let table = INTERN.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (content_id, bytes.len());
    let mut map = table.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(existing) = map.get(&key).and_then(Weak::upgrade)
        && existing.as_ref() == bytes.as_slice()
    {
        return existing;
    }
    if map.len() >= 2048 {
        map.retain(|_, weak| weak.strong_count() > 0);
    }
    let arc: Arc<[u8]> = bytes.into();
    map.insert(key, Arc::downgrade(&arc));
    arc
}

#[derive(Clone, Debug)]
enum AudioBytes {
    Owned(Arc<[u8]>),
    Mapped(MappedCache),
}

#[derive(Clone, Debug)]
pub struct EncodedAudio {
    bytes: AudioBytes,
    content_id: [u8; 32],
}

// Audio banks are already content-addressed raw byte products, so retain
// their compact hash/length wire format. One validated mapping/publication
// path handles capture, serialization and restoration.
fn bank_mapping(hash: blake3::Hash, len: usize) -> Option<MappedCache> {
    let mapped = MappedCache::open("audio_bank", &hash.to_hex())?;
    (mapped.len() == len && blake3::hash(&mapped) == hash).then_some(mapped)
}

fn publish_bank(bytes: &[u8], hash: blake3::Hash) -> Result<MappedCache, String> {
    if let Some(mapped) = bank_mapping(hash, bytes.len()) {
        return Ok(mapped);
    }
    asset_transport::cache_put("audio_bank", &hash.to_hex(), bytes)?;
    bank_mapping(hash, bytes.len())
        .ok_or_else(|| "published audio bank checksum mismatch".to_owned())
}

impl From<Vec<u8>> for EncodedAudio {
    fn from(bytes: Vec<u8>) -> Self {
        let hash = blake3::hash(&bytes);
        let mapped = if bytes.is_empty() {
            None
        } else if iwpack::recording() {
            publish_bank(&bytes, hash)
                .map_err(|error| {
                    diag::error!(Zone, "iwpack audio bank: {error}");
                })
                .ok()
        } else if iwpack::selected_contains("audio_bank", &hash.to_hex()) {
            bank_mapping(hash, bytes.len())
        } else {
            None
        };
        let content_id = *hash.as_bytes();
        let bytes = mapped.map_or_else(
            || {
                if bytes.is_empty() {
                    AudioBytes::Owned(bytes.into())
                } else {
                    AudioBytes::Owned(intern_owned_audio(content_id, bytes))
                }
            },
            AudioBytes::Mapped,
        );
        Self { bytes, content_id }
    }
}

impl Default for EncodedAudio {
    fn default() -> Self {
        Vec::new().into()
    }
}

impl EncodedAudio {
    pub fn bytes(&self) -> &[u8] {
        match &self.bytes {
            AudioBytes::Owned(bytes) => bytes,
            AudioBytes::Mapped(bytes) => bytes,
        }
    }

    pub fn content_id(&self) -> [u8; 32] {
        self.content_id
    }
}

impl std::ops::Deref for EncodedAudio {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        self.bytes()
    }
}

impl serde::Serialize for EncodedAudio {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::Error;
        if !self.bytes().is_empty() {
            publish_bank(self.bytes(), blake3::Hash::from_bytes(self.content_id))
                .map_err(S::Error::custom)?;
        }
        serde::Serialize::serialize(&(self.content_id, self.bytes().len() as u64), serializer)
    }
}

impl<'de> serde::Deserialize<'de> for EncodedAudio {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let (content_id, len): ([u8; 32], u64) = serde::Deserialize::deserialize(deserializer)?;
        let hash = blake3::Hash::from_bytes(content_id);
        if len == 0 {
            return Ok(Self::default());
        }
        let len = usize::try_from(len).map_err(D::Error::custom)?;
        let mapped = bank_mapping(hash, len)
            .ok_or_else(|| D::Error::custom("missing or invalid audio bank product"))?;
        Ok(Self {
            bytes: AudioBytes::Mapped(mapped),
            content_id,
        })
    }
}
