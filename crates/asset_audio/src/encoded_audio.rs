use std::sync::Arc;

use asset_transport::{cooked_bundle::MappedCache, iwpack};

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

impl From<Vec<u8>> for EncodedAudio {
    fn from(bytes: Vec<u8>) -> Self {
        let hash = blake3::hash(&bytes);
        let content_id = *hash.as_bytes();
        let bytes = if bytes.is_empty() {
            AudioBytes::Owned(bytes.into())
        } else {
            let key = hash.to_hex();
            let mapped = iwpack::selected_product("audio_bank", &key).or_else(|| {
                if !iwpack::recording() {
                    return None;
                }
                if let Some(mapped) = MappedCache::open("audio_bank", &key) {
                    return Some(mapped);
                }
                if let Err(e) = asset_transport::cache_put("audio_bank", &key, &bytes) {
                    diag::error!(Zone, "iwpack audio bank: {e}");
                    return None;
                }
                MappedCache::open("audio_bank", &key)
            });
            match mapped {
                Some(mapped) if blake3::hash(&mapped) == hash => AudioBytes::Mapped(mapped),
                _ => AudioBytes::Owned(bytes.into()),
            }
        };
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
        let key = blake3::Hash::from_bytes(self.content_id).to_hex();
        if !self.bytes().is_empty() && MappedCache::open("audio_bank", &key).is_none() {
            asset_transport::cache_put("audio_bank", &key, self.bytes())
                .map_err(S::Error::custom)?;
            let _ = MappedCache::open("audio_bank", &key);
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
        let mapped = MappedCache::open("audio_bank", &hash.to_hex())
            .ok_or_else(|| D::Error::custom("missing audio bank product"))?;
        if mapped.len() as u64 != len || blake3::hash(&mapped) != hash {
            return Err(D::Error::custom("audio bank product checksum mismatch"));
        }
        Ok(Self { bytes: AudioBytes::Mapped(mapped), content_id })
    }
}
