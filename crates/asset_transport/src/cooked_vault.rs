/// Content-addressed storage (CAS) vault for `iw_cook` cooked products
/// (classified material catalogs, geometry chunks, mip metadata).
///
/// Uses a trailer envelope (`[payload...][version: u32][content_hash: u64][magic: 8B]`)
/// so reads validate and strip the envelope in O(1) via `Vec::truncate` with
/// zero `memmove` of large cooked payloads.
const COOKED_VAULT_MAGIC: &[u8; 8] = b"IWLCOOK1";
const COOKED_TRAILER_LEN: usize = 4 + 8 + 8;

/// Compute a 128-bit hex content-addressed key from domain + ordered byte slices.
pub fn cooked_cas_key(domain: &str, parts: &[&[u8]]) -> String {
    let mut h1 = crate::fnv1a64(domain.as_bytes());
    let mut h2 = crate::fnv1a64(COOKED_VAULT_MAGIC);
    for part in parts {
        let len = (part.len() as u64).to_le_bytes();
        h1 = crate::fnv1a64_more(h1, &len);
        h1 = crate::fnv1a64_more(h1, part);
        h2 = crate::fnv1a64_more(h2, part);
        h2 = crate::fnv1a64_more(h2, &len);
    }
    format!("{h1:016x}{h2:016x}")
}

/// Fetch and validate a cooked CAS payload by domain, format version, and key.
/// Strips the trailer in O(1) without moving payload bytes.
pub fn cooked_cas_get(domain: &str, format_version: u32, key: &str) -> Option<Vec<u8>> {
    let mut buf = crate::cache_get(domain, key)?;
    if buf.len() < COOKED_TRAILER_LEN {
        return None;
    }
    let payload_len = buf.len() - COOKED_TRAILER_LEN;
    let trailer = &buf[payload_len..];
    if &trailer[12..20] != COOKED_VAULT_MAGIC {
        return None;
    }
    let stored_version = u32::from_le_bytes(trailer[0..4].try_into().ok()?);
    if stored_version != format_version {
        return None;
    }
    let stored_hash = u64::from_le_bytes(trailer[4..12].try_into().ok()?);
    if crate::fnv1a64(&buf[..payload_len]) != stored_hash {
        return None;
    }
    buf.truncate(payload_len);
    Some(buf)
}

/// Persist a cooked CAS payload asynchronously on a background writer thread.
pub fn cooked_cas_put_async(domain: &'static str, format_version: u32, key: String, mut payload: Vec<u8>) {
    let hash = crate::fnv1a64(&payload);
    payload.reserve_exact(COOKED_TRAILER_LEN);
    payload.extend_from_slice(&format_version.to_le_bytes());
    payload.extend_from_slice(&hash.to_le_bytes());
    payload.extend_from_slice(COOKED_VAULT_MAGIC);
    let _ = std::thread::Builder::new()
        .name("cooked-cas-put".into())
        .spawn(move || {
            let _ = crate::cache_put(domain, &key, &payload);
        });
}
