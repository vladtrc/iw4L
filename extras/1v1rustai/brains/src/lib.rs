//! Contestant [`bots::BotBrain`] implementations for the `mp_rust` 1v1 sniper arena.
//!
//! Kept outside `crates/` so experimental AI duelists never bloat or couple
//! into the core engine. Enable with `--features arena-brains` on `launcher`
//! or `bootstrap`.

mod gemini_apex;
mod grok;
mod kestrel;
mod meridian;
mod osprey;

use bots::{BotBrain, BrainSpec};

fn build_gemini_apex(seed: u64) -> Box<dyn BotBrain> {
    Box::new(gemini_apex::GeminiApex::new(seed))
}

fn build_grok(seed: u64) -> Box<dyn BotBrain> {
    Box::new(grok::Grok::new(seed))
}

fn build_kestrel(seed: u64) -> Box<dyn BotBrain> {
    Box::new(kestrel::Kestrel::new(seed))
}

fn build_osprey(seed: u64) -> Box<dyn BotBrain> {
    Box::new(osprey::Osprey::new(seed))
}

/// All contestant brains packaged in `extras/1v1rustai`.
pub const ARENA_BRAINS: &[BrainSpec] = &[
    BrainSpec {
        id: "meridian",
        summary: "Rust duelist with lane-aware search and predictive quickscopes",
        build: |seed| Box::new(meridian::Meridian::new(seed)),
    },
    BrainSpec {
        id: "kestrel",
        summary: "Rust duel controller with exposure-aware aim",
        build: build_kestrel,
    },
    BrainSpec {
        id: "gemini_apex",
        summary: "Gemini Apex — mp_rust 1v1 Sniper FFA contestant",
        build: build_gemini_apex,
    },
    BrainSpec {
        id: "osprey",
        summary: "Claude's quickscoping Rust sniper duelist",
        build: build_osprey,
    },
    BrainSpec {
        id: "grok",
        summary: "Grok — snap-ADS Rust sniper duelist",
        build: build_grok,
    },
];

/// Register all 1v1 Rust sniper arena brains into the `bots` runtime registry.
pub fn register_all() {
    bots::register_brains(ARENA_BRAINS);
}
