#[derive(Clone, Copy, Debug, Default)]
pub struct SkinFailure {
    pub reason: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WorldPresentAck {
    pub at: Option<std::time::Instant>,
}
