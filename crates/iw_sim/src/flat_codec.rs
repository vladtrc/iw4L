//! Versioned serialization for pure authority row blocks. Each block has its
//! own identity; an incompatible schema cannot be admitted accidentally.
use bincode::Options;
use serde::{Serialize, de::DeserializeOwned};

pub(crate) fn encode<T: Serialize>(magic: &[u8; 8], value: &T) -> Result<Vec<u8>, bincode::Error> {
    let mut bytes = magic.to_vec();
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .serialize_into(&mut bytes, value)?;
    Ok(bytes)
}

pub(crate) fn decode<T: DeserializeOwned>(
    magic: &[u8; 8],
    bytes: &[u8],
) -> Result<T, bincode::Error> {
    let payload = bytes.strip_prefix(magic).ok_or_else(|| {
        Box::new(bincode::ErrorKind::Custom(
            "unknown authority block version".into(),
        ))
    })?;
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .with_limit(payload.len() as u64)
        .reject_trailing_bytes()
        .deserialize(payload)
}
