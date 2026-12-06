pub mod catalog;
mod iw4_campaign_catalog;
pub mod iw4_catalog;
pub mod iw4_startup;

pub(crate) fn iw4_builtins() -> &'static [catalog::Builtin] {
    static ALL: std::sync::OnceLock<Vec<catalog::Builtin>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        iw4_catalog::IW4_COMMON
            .iter()
            .chain(iw4_catalog::IW4_MP_ONLY.iter())
            .cloned()
            .collect()
    })
}
