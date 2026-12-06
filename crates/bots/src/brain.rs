use math_iw4::angle_subtract;
use movement_iw4::ANGLE2SHORT;
use playerstate_iw4::UserCmd;
use sim::ClientId;

use crate::nav::NavGraph;
use crate::observation::BotObservation;
use crate::query::WorldQuery;

/// Per-tick authoritative inputs handed to a [`BotBrain`].
///
/// Everything a fair bot is allowed to read or query lives here:
/// - `obs`: the bot's own state, inventory, and perception results for this tick.
/// - `world`: budgeted line-of-sight, shot-ray, and hull-trace queries.
/// - `nav`: the map's baked navigation graph (once navigation has finished baking).
/// - `astar_budget`: shared A* expansion quota remaining for this tick.
/// - `dt_ms`: fixed authority tick step in milliseconds (50 ms at 20 Hz).
pub struct BrainContext<'a> {
    pub obs: &'a BotObservation,
    pub world: &'a mut dyn WorldQuery,
    pub nav: Option<&'a NavGraph>,
    pub astar_budget: &'a mut u32,
    pub dt_ms: i32,
}

/// Pluggable controller interface for an IW4L host bot.
///
/// Each bot slot owns one boxed `BotBrain` instance. On every authority tick
/// while the bot is alive, the host builds a [`BotObservation`] through the
/// shared perception pipeline (`sensor::observe_focused`), invokes [`BotBrain::think`],
/// stamps `cmd.server_time`, and feeds the returned [`UserCmd`] into the
/// authoritative simulation — identically to a human player's input stream.
pub trait BotBrain: Send + std::fmt::Debug {
    /// Stable registry identifier for this brain (e.g. `"default"`).
    fn kind(&self) -> &'static str;

    /// Optional committed target so perception prioritizes refreshing LOS on
    /// this client before spending its probe budget on other candidates.
    fn focus_target(&self) -> Option<ClientId> {
        None
    }

    /// Called on ticks where the bot is not alive (e.g. dead or spectating) so
    /// the brain can cancel in-flight navigation or reset transient state.
    fn on_inactive(&mut self) {}

    /// Optional free-form status string emitted as `debug.note` on Perfetto
    /// `bot_tick` events when `IW4L_PERF=1` is active. Use this to tag your
    /// brain's internal state (e.g. `"quickscope:charge"`, `"flank:tower"`) for
    /// post-match PerfettoSQL analysis via `cargo xtask query`.
    fn debug_note(&self) -> Option<&str> {
        None
    }

    /// Produce one [`UserCmd`] for the current authority tick.
    ///
    /// Note: the host stamps `cmd.server_time` after this call returns.
    /// Use [`encode_viewangles`] to convert desired world viewangles (degrees)
    /// into `UserCmd.angles` while accounting for `obs.self_state.delta_angles`.
    fn think(&mut self, ctx: &mut BrainContext<'_>) -> UserCmd;
}

/// Convert desired world viewangles `[pitch, yaw, roll]` (degrees) into the
/// 16-bit `UserCmd.angles` representation, compensating for `delta_angles`.
pub fn encode_viewangles(desired_deg: [f32; 3], delta_angles_deg: [f32; 3]) -> [i32; 3] {
    [
        (angle_subtract(desired_deg[0], delta_angles_deg[0]) * ANGLE2SHORT).round() as i32,
        (angle_subtract(desired_deg[1], delta_angles_deg[1]) * ANGLE2SHORT).round() as i32,
        (angle_subtract(desired_deg[2], delta_angles_deg[2]) * ANGLE2SHORT).round() as i32,
    ]
}
