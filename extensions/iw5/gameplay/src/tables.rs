pub use asset_game::is_cac_table;

pub fn capture(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    header: ext_iw5_fastfile::Ptr,
) -> Option<asset_game::CapturedStringTable> {
    capture_if(s, header, is_cac_table)
}

pub(crate) fn capture_if(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    header: ext_iw5_fastfile::Ptr,
    accept: impl Fn(&str) -> bool,
) -> Option<asset_game::CapturedStringTable> {
    asset_game::capture_string_table(
        header,
        [
            s.layout(4, 8),
            s.layout(8, 12),
            s.layout(12, 16),
            s.layout(ext_iw5_fastfile::size::STRING_TABLE_CELL, 16),
        ],
        |p, at| match s.ptr_at(p, at).ok()? {
            ext_iw5_fastfile::ZonePtr::Offset(p) => Some(s.resolve_alias(p)),
            _ => None,
        },
        |p, at| s.i32_at(p, at).unwrap_or(0),
        |p| s.cstr(p).ok().unwrap_or("").to_owned(),
        |p, at| p.at(at),
        accept,
    )
}
