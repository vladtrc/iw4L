




pub const SCOREBAR_LOC_GAMETYPE_DM: &str = "MPUI_DEATHMATCH";

pub const SCOREBAR_LOC_GAMETYPE_WAR: &str = "MPUI_WAR";

pub const SCOREBAR_LOC_GAMETYPE_DOM: &str = "MPUI_DOMINATION";



#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScorebarRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const SCOREBAR_BACKDROP: ScorebarRect = ScorebarRect {
    x: 0.0,
    y: -62.6667,
    w: 341.3333,
    h: 42.6667,
};

pub const SCOREBAR_TOP_BG: ScorebarRect = ScorebarRect {
    x: 88.0,
    y: -44.0,
    w: 128.0,
    h: 12.0,
};

pub const SCOREBAR_TOP_FILL: ScorebarRect = ScorebarRect {
    x: 88.0,
    y: -44.0,
    w: 114.6667,
    h: 12.0,
};

pub const SCOREBAR_TOP_CAP: ScorebarRect = ScorebarRect {
    x: 202.6667,
    y: -44.0,
    w: 10.6667,
    h: 12.0,
};

pub const SCOREBAR_BOTTOM_BG: ScorebarRect = ScorebarRect {
    x: 88.0,
    y: -30.6667,
    w: 128.0,
    h: 10.6667,
};

pub const SCOREBAR_BOTTOM_FILL: ScorebarRect = ScorebarRect {
    x: 88.0,
    y: -30.6667,
    w: 114.6667,
    h: 10.6667,
};

pub const SCOREBAR_BOTTOM_CAP: ScorebarRect = ScorebarRect {
    x: 202.6667,
    y: -30.6667,
    w: 10.6667,
    h: 10.6667,
};

pub const SCOREBAR_STATUS: ScorebarRect = ScorebarRect {
    x: 65.3333,
    y: -44.6667,
    w: 0.6667,
    h: 0.6667,
};

pub const SCOREBAR_LOCAL_SCORE: ScorebarRect = ScorebarRect {
    x: 60.0,
    y: -46.6667,
    w: 16.0,
    h: 16.0,
};

pub const SCOREBAR_LEAD_SCORE: ScorebarRect = ScorebarRect {
    x: 72.0,
    y: -32.6667,
    w: 0.6667,
    h: 0.6667,
};

pub const SCOREBAR_CLOCK: ScorebarRect = ScorebarRect {
    x: 5.3333,
    y: -58.6667,
    w: 54.6667,
    h: 54.6667,
};







pub const SCOREBAR_COLOR_TOP_FILL: [f32; 4] = [0.630, 0.860, 0.600, 1.0];

pub const SCOREBAR_COLOR_BOTTOM_FILL: [f32; 4] = [0.780, 0.278, 0.239, 1.0];

pub const SCOREBAR_COLOR_TRACK: [f32; 4] = [0.750, 0.750, 0.750, 1.0];

pub const SCOREBAR_COLOR_BACKDROP: [f32; 4] = [1.0, 1.0, 1.0, 0.650];




#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScorebarStatus {
    Gametype,
    Winning,
    Losing,
    Tied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScorebarCycleSlot {
    Blank,
    Gametype,
    Standing,
}

#[must_use]
pub fn scorebar_gametype_loc_key(token: &str) -> Option<&'static str> {
    match token.as_bytes() {
        b"dm" => Some(SCOREBAR_LOC_GAMETYPE_DM),
        b"war" => Some(SCOREBAR_LOC_GAMETYPE_WAR),
        b"dom" => Some(SCOREBAR_LOC_GAMETYPE_DOM),
        _ => None,
    }
}
