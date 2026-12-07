mod gemini_apex;
mod kestrel;
mod osprey;

use crate::brain::BotBrain;
use crate::controller::HostController;

/// Default built-in bot brain identifier.
pub const DEFAULT_BRAIN: &str = "default";

/// Registration entry for a selectable [`BotBrain`] implementation.
#[derive(Clone, Copy)]
pub struct BrainSpec {
    pub id: &'static str,
    pub summary: &'static str,
    pub build: fn(u64) -> Box<dyn BotBrain>,
}

fn build_default(seed: u64) -> Box<dyn BotBrain> {
    Box::new(HostController::new(seed))
}

fn build_gemini_apex(seed: u64) -> Box<dyn BotBrain> {
    Box::new(gemini_apex::GeminiApex::new(seed))
}

/// All registered bot brains available to `bot add ... brain=<id>` and `iw4l arena`.
///
/// Contestants add their own module under `crates/bots/src/brains/<slug>.rs`
/// (or `<slug>/mod.rs`) implementing [`BotBrain`], and register one `BrainSpec`
/// entry here.
pub const REGISTRY: &[BrainSpec] = &[
    BrainSpec {
        id: DEFAULT_BRAIN,
        summary: "Built-in IW4L HostController baseline",
        build: build_default,
    },
    BrainSpec {
        id: "kestrel",
        summary: "Rust duel controller with exposure-aware aim",
        build: |seed| Box::new(kestrel::Kestrel::new(seed)),
    },
    BrainSpec {
        id: "gemini_apex",
        summary: "Gemini Apex — mp_rust 1v1 Sniper FFA contestant",
        build: build_gemini_apex,
    },
    BrainSpec {
        id: "osprey",
        summary: "Claude's quickscoping Rust sniper duelist",
        build: |seed| Box::new(osprey::Osprey::new(seed)),
    },
];

/// Instantiate a registered brain by identifier (case-insensitive).
pub fn create_brain(id: &str, seed: u64) -> Option<Box<dyn BotBrain>> {
    REGISTRY
        .iter()
        .find(|spec| spec.id.eq_ignore_ascii_case(id))
        .map(|spec| (spec.build)(seed))
}

/// Return the canonical identifier for `id` if it is registered.
pub fn resolve_brain_id(id: &str) -> Option<&'static str> {
    REGISTRY
        .iter()
        .find(|spec| spec.id.eq_ignore_ascii_case(id))
        .map(|spec| spec.id)
}

/// All registered brain identifiers in registry order.
pub fn brain_ids() -> Vec<&'static str> {
    REGISTRY.iter().map(|spec| spec.id).collect()
}
