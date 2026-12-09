pub mod brain;
pub mod brains;
pub mod controller;
mod intent;
mod memory;
mod motor;
pub mod nav;
pub mod observation;
mod plugin;
pub mod query;
mod roster;
mod sensor;
mod task;
pub mod telemetry;
pub mod unique_loadout;
mod weapon;

pub use brain::{BotBrain, BrainContext, encode_viewangles};
pub use brains::{
    BrainSpec, DEFAULT_BRAIN, brain_ids, create_brain, register_brain, register_brains,
    registered_brains, resolve_brain_id,
};

pub use controller::HostController;
pub use intent::{BotIntent, MotorReport, MoveMode, PathOutcome};
pub use nav::{
    NAV_HULL, NAV_SCHEMA, NavEdge, NavGraph, PathError, RouteStep, RouteWork, SupportProbe,
    TraversalKind, bake, bake_seeded, brush_bounds, find_route_resumable, playable_bounds,
    roam_node, supported_walk,
};
pub use observation::{
    BotEvent, BotObservation, Contact, DEFAULT_OBJECTIVE_RADIUS, KnowledgeSource, ModeObjective,
    ObjectiveAction, SelfState, Stance, TeamRole, Visibility, WeaponAction, WeaponClass,
    WeaponFacts, WeaponSlot,
};
pub use plugin::{
    BotsPlugin, BotsState, fixed_think, pre_update_boot_and_tp, pre_update_fill_and_add,
    pre_update_prepare_navigation,
};
pub use query::{
    Budgeted, HullTrace, ObstacleKind, QueryDenied, QueryResult, SightSample, TraceBudget,
    WalkSample, WorldQuery,
};
pub use roster::{
    BotAddQueue, BotAddRequest, BotFireQueue, BotHold, BotRoster, BotSide, BotTpQueue,
    BotTpRequest, BotTpTarget, BotTpWhere, MAX_HOST_BOTS,
};
pub use sensor::{observe, observe_focused};
pub use task::{ActionStage, Decision, SwitchReason, Task, TaskKind};
pub use weapon::{WeaponAct, WeaponFailure, WeaponSkill, WeaponStatus};
