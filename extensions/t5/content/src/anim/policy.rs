use asset_anim::{AnimationFamily, TREYARCH_ANIM_GRAMMAR};
pub const POLICY: AnimationFamily = AnimationFamily {
    grammar: &TREYARCH_ANIM_GRAMMAR,
    select_referenced_leaves: true,
    use_type_aliases: false,
    decode_source: asset_anim::decode_standard_source,
};
