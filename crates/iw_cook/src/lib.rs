//! `iw_cook` — Cook, Asset, CAS Vault, and Tail/High Mip-Streaming layer.
//!
//! Architectural boundary: depends on zero simulation (`iw_sim`) and zero GPU
//! runtime (`iw_gpu`) crates. All raw fastfile/IWD ingestion, content-addressed
//! caching (`cooked_vault`, `zone_vault`), mip-chain streaming, and asset catalog
//! preparation live behind this boundary.

pub use asset_anim as anim;
pub use asset_audio as audio;
pub use asset_core as core;
pub use asset_game as game;
pub use asset_iw4 as iw4;
pub use asset_material as material;
pub use asset_model as model;
pub use asset_transport as transport;
pub use asset_transport::cooked_vault;
pub use asset_transport::cooked_bundle::CookedBundle;
pub use asset_world as world;
pub use assets as session_load;
