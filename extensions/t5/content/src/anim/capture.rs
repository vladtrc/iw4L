use asset_anim::{XAnimBuild, capture_native_xanim};
use asset_core::FamilyId;
pub fn capture(
    catalog: &mut XAnimBuild,
    s: &ext_t5_fastfile::ZoneStream<'_>,
    strings: &ext_t5_fastfile::ScriptStrings,
    geometry: ext_t5_fastfile::XAnimPartsGeometry,
) {
    capture_native_xanim(
        catalog,
        FamilyId::new("t5"),
        geometry,
        ext_t5_fastfile::size::XANIM_NOTIFY_INFO,
        |p| s.cstr(p).ok(),
        |sid| strings.get(s, sid),
        |p, off, len| s.slice_at(p, off, len).ok(),
    );
}
