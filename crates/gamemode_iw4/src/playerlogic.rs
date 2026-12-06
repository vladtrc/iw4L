pub const MP_CONNECTED: &str = "MP_CONNECTED";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TimeUntilSpawn {
    Seconds(f32),
    WaveBased,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RespawnStatus {
    pub in_grace: bool,
    pub has_spawned: bool,
    pub game_ended: bool,
    pub on_respawn_delay: Option<f32>,
    pub team_kill_punish: bool,
    pub elapsed_since_timer_s: Option<f32>,
    pub tactical_insertion: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RespawnRules {
    pub player_respawn_delay: f32,
    pub teamkill_delay: f32,
    pub tactical_insertion_delay: f32,
    pub wave_based: bool,
}


pub const MP_GLOBAL_INTERMISSION: &str = "mp_global_intermission";
