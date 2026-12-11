pub use asset_game::is_cac_table;

pub fn capture(
    s: &ext_t5_fastfile::ZoneStream<'_>,
    header: ext_t5_fastfile::Ptr,
) -> Option<asset_game::CapturedStringTable> {
    asset_game::capture_string_table(
        header,
        [4, 8, 12, ext_t5_fastfile::size::STRING_TABLE_CELL],
        |p, at| match s.ptr_at(p, at).ok()? {
            ext_t5_fastfile::ZonePtr::Offset(p) => Some(s.resolve_alias(p)),
            _ => None,
        },
        |p, at| s.i32_at(p, at).unwrap_or(0),
        |p| s.cstr(p).ok().unwrap_or("").to_owned(),
        |p, at| p.at(at),
        |_| true,
    )
}
