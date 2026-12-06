use asset_anim::{AnimationFamily, TREYARCH_ANIM_GRAMMAR};
fn decode_source(name: &str, data: &[u8], zlib_compressed: bool) -> Result<Vec<u8>, String> {
    if !zlib_compressed && name == asset_anim::MULTIPLAYER_ANIMTREE_PATH {
        let size = u32::from_le_bytes(
            data.get(..4)
                .ok_or("animation source missing size prefix")?
                .try_into()
                .unwrap(),
        ) as usize;
        let bytes = asset_transport::inflate_deflate(&data[4..], size)?;
        if bytes.len() != size {
            return Err("animation source decoded size mismatch".to_owned());
        }
        Ok(bytes)
    } else {
        asset_anim::decode_standard_source(name, data, zlib_compressed)
    }
}
pub const POLICY: AnimationFamily = AnimationFamily {
    grammar: &TREYARCH_ANIM_GRAMMAR,
    select_referenced_leaves: true,
    use_type_aliases: true,
    decode_source,
};
