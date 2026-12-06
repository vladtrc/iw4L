#![no_std]
#![forbid(unsafe_code)]

pub mod anchors {
    pub const FLAG_PRIMARY: &str = "flag_primary";
}
pub mod animated_models;
pub mod damage_feedback;
pub mod dd;
pub mod dom;
pub mod end_game;
pub mod ffa;
pub mod gamelogic;
pub mod globallogic;
pub mod kind;
pub mod load {
    pub const REQUIRED_MAP_ASPECT_RATIO_DEFAULT: f32 = 1.0;
}
mod parse_scores;
pub mod perks;
pub mod phase;
pub mod playerlogic;
pub mod prematch;
pub mod progression;
pub mod radius_damage;
mod score;
pub mod stuck_in_client;
pub mod suicide;
pub mod teams;
pub mod visuals {
    pub const EV_PLAY_FX: &str = "EV_PLAY_FX";
}

pub use animated_models::{
    FAN_BLADE_ROTATE_TIME, FanBladeRotateChannel, fan_blade_dots, fan_blade_right,
    fan_blade_rotate_channel, fan_blade_rotate_delta,
};

pub use damage_feedback::{DAMAGE_FEEDBACK_SHADER, HIT_ALERT_ALIAS};
pub use ffa::{GAMETYPE_DIALOG_LINE};
pub use gamelogic::{USE_START_SPAWNS_AT_START};

pub use kind::GameModeKind;

pub use parse_scores::{PARSE_SCORES_CAP, ParsedScores, parse_scores};
pub use perks::copycat_weapnext_bind_active;
pub use phase::Team;
pub use playerlogic::{
    MP_CONNECTED, MP_GLOBAL_INTERMISSION, RespawnRules, RespawnStatus,
    };
pub use prematch::{
    DEFAULT_ALLIES_CHARSET, DEFAULT_AXIS_CHARSET, FACTION_ICON_COL, FACTION_TABLE,
    FACTION_VOICE_PREFIX_COL, MATCH_START_MS, PrematchStep,
};

pub use radius_damage::{
    G_CAN_DAMAGE_CONTENTS_MASK, can_damage_player_vis_scale, radius_damage_amount,
    radius_damage_area_half_extent, radius_damage_distance_to_aabb,
};
pub use score::Score;

pub use stuck_in_client::{G_PLAYER_COLLISION_EJECT_SPEED_DEFAULT, StuckClient, stuck_in_client};
pub use teams::{TEAM_COLOR_ALLIES, TEAM_COLOR_AXIS, TEAM_COLOR_ENEMY_TEAM, TEAM_COLOR_MY_TEAM};
