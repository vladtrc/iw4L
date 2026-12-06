//! `iw_sim` — Pure deterministic simulation, GSC VM, physics, weapons, bots, and netcode.
//!
//! Architectural boundary: depends on zero GPU or rendering crates (`iw_gpu`,
//! `render_*`, `gpu_core`). All game-family differences enter through data-driven
//! policies (`ScriptPolicy`) rather than hardcoded `FamilyId` branches.

pub use bots;
pub use fx;
pub use net;
pub use replay;
pub use sim;
pub use sim::script::families::ScriptPolicy;
