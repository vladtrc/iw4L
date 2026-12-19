pub(crate) const CONTENT_ID_SEED: u64 = 0xcbf2_9ce4_8422_2325;

pub(crate) fn mix_content_id(id: &mut u64, word: u64) {
    *id ^= word;
    *id = id.wrapping_mul(0x0000_0100_0000_01b3);
}

pub(crate) fn mix_content_bytes(id: &mut u64, bytes: &[u8]) {
    mix_content_id(id, bytes.len() as u64);
    for chunk in bytes.chunks(8) {
        let mut word = 0u64;
        for (i, b) in chunk.iter().enumerate() {
            word |= u64::from(*b) << (8 * i);
        }
        mix_content_id(id, word);
    }
}
