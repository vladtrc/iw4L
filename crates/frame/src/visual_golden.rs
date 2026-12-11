//! Explicit diagnostic scenario: freeze the authority and presentation on one
//! known tick. This is not used during regular play or ordinary screenshots.
pub const TICK: u32 = 60;

pub fn tick_limit() -> Option<u32> {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    (*ENABLED.get_or_init(|| std::env::var_os("IW4L_VISUAL_GOLDEN").is_some_and(|v| v == "1")))
        .then_some(TICK)
}
