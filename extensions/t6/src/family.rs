use asset_core::FamilyId;

pub const ID: FamilyId = FamilyId::new("t6");

game_family::extension_family! {
    root: crate,
    id: ID,
    version: ext_t6_fastfile::ZONE_VERSION_PC,
    magics: &[ext_t6_fastfile::MAGIC_SIGNED],
    localized: |language: &str| vec![format!("{language}_patch_mp"), format!("{language}_ui_mp"), format!("{language}_code_post_gfx_mp")],
    folder: ("black_ops_2", "Black Ops II", 20),
    bot_weapons: &[],
    impact_fx: asset_game::extended_impact_row,
    lane: &crate::lane::t6::T6Lane,
    compiler: &crate::material::compiler::T6Compiler,
    adapter: Some(&crate::material::adapter::T6MaterialAdapter),
    // No script catalog: maps run under IW4 rules.
    script: None,
    behavior: None,
}
