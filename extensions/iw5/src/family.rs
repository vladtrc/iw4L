use asset_core::FamilyId;

pub const ID: FamilyId = FamilyId::new("iw5");

game_family::extension_family! {
    root: crate,
    id: ID,
    version: ext_iw5_fastfile::ZONE_VERSION_PC,
    magics: &[ext_iw5_fastfile::MAGIC_SIGNED, ext_iw5_fastfile::MAGIC_UNSIGNED],
    localized: |_: &str| vec!["localized_common_mp".to_owned()],
    folder: ("modern_warfare_3", "Modern Warfare 3", 30),
    bot_weapons: crate::bots::WEAPONS,
    impact_fx: asset_game::extended_impact_row,
    lane: &crate::lane::iw5::Iw5Lane,
    compiler: &crate::material::compiler::Iw5Compiler,
    // IW5 captures the IW4 vertex layout, so the reference adapter prepares it.
    adapter: None,
    // No script catalog: maps run under IW4 rules.
    script: None,
    behavior: None,
}
