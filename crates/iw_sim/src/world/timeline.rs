//! Flat serializable authority timing and random-generator state. No asset,
//! platform or presentation references are retained in this state block.
use super::{ClientId, MatchPhase, MatchRng, ProjectileId, RngDomain, ShotId};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SimTimeline {
    pub(super) running: bool,
    pub(super) phase: MatchPhase,
    pub(super) round_serial: u32,
    pub(super) match_elapsed_ms: u32,
    pub(super) prematch: gamemode_iw4::PrematchStep,
    pub(super) max_alive_seen: u32,
    pub(super) game_win_winner: Option<ClientId>,
    pub(super) placement_cointoss_unwired: u32,
    pub(super) root_seed: u64,
    pub(super) spawn_rng: MatchRng,
    pub(super) combat_rng: MatchRng,
    pub(super) bot_rng: MatchRng,
    pub(super) next_shot: ShotId,
    pub(super) next_projectile: ProjectileId,
    pub(super) num_kills: u32,
    pub(super) stuck_holdrand: u32,
    pub(super) anim_event_seed: u32,
    pub(super) use_start_spawns: bool,
    pub(super) item_pickup_seq: u32,
    pub(super) raised_pickup_seq: u32,
}

impl Default for SimTimeline {
    fn default() -> Self {
        Self {
            running: false,
            phase: MatchPhase::Warmup,
            round_serial: 1,
            match_elapsed_ms: 0,
            prematch: gamemode_iw4::PrematchStep::default(),
            max_alive_seen: 0,
            game_win_winner: None,
            placement_cointoss_unwired: 0,
            root_seed: 0,
            spawn_rng: MatchRng::from_root(0, RngDomain::Spawn),
            combat_rng: MatchRng::from_root(0, RngDomain::Combat),
            bot_rng: MatchRng::from_root(0, RngDomain::Bot),
            next_shot: ShotId(1),
            next_projectile: ProjectileId(1),
            num_kills: 0,
            stuck_holdrand: 0,
            anim_event_seed: 1,
            use_start_spawns: gamemode_iw4::USE_START_SPAWNS_AT_START,
            item_pickup_seq: 0,
            raised_pickup_seq: 0,
        }
    }
}

impl SimTimeline {
    pub fn encode(&self) -> Result<Vec<u8>, bincode::Error> {
        crate::flat_codec::encode(b"IWTIME01", self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, bincode::Error> {
        crate::flat_codec::decode(b"IWTIME01", bytes)
    }
}
