use asset_core::FamilyId;

pub const ID: FamilyId = FamilyId::new("t5");

game_family::extension_family! {
    root: crate,
    id: ID,
    version: ext_t5_fastfile::ZONE_VERSION_PC,
    magics: &[ext_t5_fastfile::MAGIC_SIGNED, ext_t5_fastfile::MAGIC_UNSIGNED],
    localized: |language: &str| vec![format!("{language}_code_post_gfx_mp"), format!("{language}_common_mp"), format!("{language}_ui_mp")],
    folder: ("black_ops", "Black Ops", 10),
    bot_weapons: crate::bots::WEAPONS,
    impact_fx: asset_game::extended_impact_row,
    lane: &crate::lane::t5::T5Lane,
    compiler: &crate::material::compiler::T5Compiler,
    adapter: Some(&asset_material::runtime::Sm3MaterialAdapter),
    script: Some(crate::script::script_registration()),
    behavior: Some(&crate::script::destructible::DestructibleBehavior),
}
