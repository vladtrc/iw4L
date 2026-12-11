use asset_game::{LocalizeCatalog, MenuCatalog, MenuDef};
use hud_iw4::{ExprError, ExprHost, Operand, WeaponLockView, scorebar_gametype_loc_key};

use crate::playercard::UiLocalVars;

#[derive(Clone, Copy, Default)]
pub(crate) enum RankScores {
    #[default]
    None,
    Zero,
    TopTwo(i32, i32),
}

#[derive(Clone, Copy, Default)]
pub(crate) struct HudExprContext<'a> {
    pub ms: i32,
    pub menu: Option<&'a MenuDef>,
    pub catalog: Option<&'a MenuCatalog>,
    pub localize: Option<&'a LocalizeCatalog>,
    pub dvars: sim::ScriptDvars<'a>,
    pub local_vars: Option<&'a UiLocalVars>,
    pub kind: Option<gamemode_iw4::GameModeKind>,
    pub team: Option<i32>,
    pub team_scores: [i32; 3],
    pub other_team_score: Option<i32>,
    pub player_score: Option<i32>,
    pub time_left: Option<i32>,
    pub rank_scores: RankScores,
    pub weapon_lock: Option<WeaponLockView>,
    pub weapon_script: Option<&'a str>,
    pub game_ended: Option<bool>,
    pub splitscreen_zero: bool,
    pub in_killcam: bool,
    pub ui_active: bool,
    pub scores_open: bool,
    pub missilecam: bool,
    pub emp_jammed: bool,
    pub flashbanged: Option<i32>,
    pub selecting_location: bool,
    pub selecting_direction: bool,
    pub spectating_client: bool,
    pub radar_jam_intensity: Option<f32>,
    pub empty_perk: bool,
}

impl HudExprContext<'_> {
    pub(crate) fn static_dvar_name(&self, index: i32) -> Result<&str, ExprError> {
        self.menu
            .and_then(|m| m.static_dvar_name(index))
            .ok_or(ExprError::Host("static dvar name"))
    }
}

impl ExprHost for HudExprContext<'_> {
    fn milliseconds(&self) -> i32 {
        self.ms
    }
    fn static_dvar_int(&self, index: i32) -> Result<i32, ExprError> {
        self.dvar_int(self.static_dvar_name(index)?)
    }
    fn team_field(&self, field: &str) -> Result<Operand, ExprError> {
        let team = self.team.ok_or(ExprError::Host("team field"))?;
        if field.eq_ignore_ascii_case("name") {
            Ok(Operand::Str(entity_iw4::get_team_name(team).to_owned()))
        } else if field.eq_ignore_ascii_case("team") {
            Ok(Operand::Int(team))
        } else if field.eq_ignore_ascii_case("score") {
            Ok(Operand::Int(
                self.team_scores.get(team as usize).copied().unwrap_or(0),
            ))
        } else {
            Err(ExprError::Host("team field"))
        }
    }
    fn player_field(&self, field: &str) -> Result<Operand, ExprError> {
        if let Some(score) = self.player_score
            && field.eq_ignore_ascii_case("score")
        {
            return Ok(Operand::Int(score));
        }
        Err(ExprError::Host("player field"))
    }
    fn other_team_field(&self, field: &str) -> Result<Operand, ExprError> {
        if let Some(score) = self.other_team_score
            && field.eq_ignore_ascii_case("score")
        {
            return Ok(Operand::Int(score));
        }
        Err(ExprError::Host("other team field"))
    }
    fn local_var_string(&self, name: &str) -> Result<Operand, ExprError> {
        Ok(Operand::Str(
            self.local_vars
                .map_or_else(String::new, |lv| lv.string(name)),
        ))
    }
    fn local_var_int(&self, name: &str) -> Result<i32, ExprError> {
        Ok(self.local_vars.map_or(0, |lv| lv.int(name)))
    }
    fn time_left(&self) -> Result<i32, ExprError> {
        self.time_left.ok_or(ExprError::Host("timeleft"))
    }
    fn score_at_rank(&self, rank: i32) -> Result<i32, ExprError> {
        match self.rank_scores {
            RankScores::None => Err(ExprError::Host("score")),
            RankScores::Zero => Ok(0),
            RankScores::TopTwo(r1, r2) => match rank {
                1 => Ok(r1),
                2 => Ok(r2),
                _ => Err(ExprError::Host("score rank")),
            },
        }
    }
    fn gametype_name(&self) -> Result<Operand, ExprError> {
        gametype_display_name(self.kind.ok_or(ExprError::Host("gametype"))?, self.localize)
    }
    fn weapon_lock(&self) -> Result<WeaponLockView, ExprError> {
        self.weapon_lock.ok_or(ExprError::Host("weapon lock"))
    }
    fn dvar_int(&self, name: &str) -> Result<i32, ExprError> {
        if let Some(value) = self.dvars.int(name) {
            return Ok(value);
        }
        if let Some(ended) = self.game_ended
            && name.eq_ignore_ascii_case("scr_gameended")
        {
            return Ok(i32::from(ended));
        }
        if self.splitscreen_zero && name.eq_ignore_ascii_case("splitscreen") {
            return Ok(0);
        }
        Err(ExprError::Host("dvarint"))
    }
    fn table_lookup(
        &self,
        table: &str,
        col0: i32,
        key: &str,
        result_col: i32,
    ) -> Result<Operand, ExprError> {
        let Some(t) = self.catalog.and_then(|c| c.string_table(table)) else {
            return Ok(Operand::Str(String::new()));
        };
        Ok(Operand::Str(
            t.lookup_row_in_col(col0, key)
                .map(|row| t.cell(row, result_col).to_owned())
                .unwrap_or_default(),
        ))
    }
    fn table_lookup_by_row(&self, table: &str, row: i32, col: i32) -> Result<Operand, ExprError> {
        let Some(t) = self.catalog.and_then(|c| c.string_table(table)) else {
            return Ok(Operand::Str(String::new()));
        };
        Ok(Operand::Str(t.cell(row, col).to_owned()))
    }
    fn get_perk(&self, _name: &str) -> Result<Operand, ExprError> {
        if self.empty_perk {
            Ok(Operand::Str(String::new()))
        } else {
            Err(ExprError::Host("perk"))
        }
    }
    fn in_killcam(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.in_killcam))
    }
    fn ui_active(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.ui_active))
    }
    fn scoreboard_visible(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.scores_open))
    }
    fn menu_is_open(&self, name: &str) -> Result<i32, ExprError> {
        Ok(i32::from(
            self.scores_open && name.eq_ignore_ascii_case("scoreboard"),
        ))
    }
    fn flashbanged(&self) -> Result<i32, ExprError> {
        self.flashbanged.ok_or(ExprError::Host("flashbanged"))
    }
    fn missilecam(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.missilecam))
    }
    fn selecting_location(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.selecting_location))
    }
    fn selecting_direction(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.selecting_direction))
    }
    fn spectating_client(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.spectating_client))
    }
    fn weapon_name(&self) -> Result<Operand, ExprError> {
        self.weapon_script
            .map(|s| Operand::Str(s.to_owned()))
            .ok_or(ExprError::Host("weaponname"))
    }
    fn emp_jammed(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.emp_jammed))
    }
    fn radar_jam_intensity(&self) -> Result<f32, ExprError> {
        self.radar_jam_intensity
            .ok_or(ExprError::Host("radarjamintensity"))
    }
}

pub(crate) fn match_game_ended(snapshot: Option<&sim::Snapshot>) -> bool {
    snapshot.is_some_and(|s| {
        matches!(
            s.meta.phase,
            sim::MatchPhase::Intermission | sim::MatchPhase::PostGame
        )
    })
}

pub(crate) fn gametype_display_name(
    kind: gamemode_iw4::GameModeKind,
    localize: Option<&LocalizeCatalog>,
) -> Result<Operand, ExprError> {
    let key = scorebar_gametype_loc_key(kind.token()).ok_or(ExprError::Host("gametype loc"))?;
    let text = localize
        .and_then(|l| l.text(key))
        .ok_or(ExprError::Host("gametype localization"))?;
    Ok(Operand::Str(text.to_owned()))
}

pub(crate) fn localize_template(
    localize: Option<&LocalizeCatalog>,
    args: &[Operand],
    strict_numeric: bool,
) -> Result<String, ExprError> {
    let Some(Operand::Str(key)) = args.first() else {
        return Err(ExprError::Host("locstring template"));
    };
    let template = localize
        .and_then(|l| l.text(key.trim_start_matches('@')))
        .ok_or(ExprError::Host("locstring localization"))?;
    let values = args[1..]
        .iter()
        .map(|arg| match arg {
            Operand::Int(v) => Ok(v.to_string()),
            Operand::Float(v) => Ok(format!("{v}")),
            Operand::Str(s) if !strict_numeric => Ok(localize
                .and_then(|l| l.text(s.trim_start_matches('@')))
                .map_or_else(|| s.clone(), str::to_owned)),
            Operand::Str(_) => Err(ExprError::Host("locstring non-numeric insertion")),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find("&&") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 2..];
        if let Some(digit @ b'1'..=b'9') = tail.as_bytes().first().copied() {
            if let Some(value) = values.get((digit - b'1') as usize) {
                out.push_str(value);
            } else if strict_numeric {
                return Err(ExprError::Host("locstring missing insertion"));
            }
            rest = &tail[1..];
        } else {
            out.push_str("&&");
            rest = tail;
        }
    }
    out.push_str(rest);
    Ok(out)
}

macro_rules! delegate_expr_base {
    ($field:ident) => {
        fn milliseconds(&self) -> i32 {
            self.$field.milliseconds()
        }
        fn time_left(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.time_left()
        }
        fn score_at_rank(&self, rank: i32) -> Result<i32, hud_iw4::ExprError> {
            self.$field.score_at_rank(rank)
        }
        fn weapon_lock(&self) -> Result<hud_iw4::WeaponLockView, hud_iw4::ExprError> {
            self.$field.weapon_lock()
        }
        fn in_killcam(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.in_killcam()
        }
        fn ui_active(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.ui_active()
        }
        fn scoreboard_visible(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.scoreboard_visible()
        }
        fn flashbanged(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.flashbanged()
        }
        fn missilecam(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.missilecam()
        }
        fn selecting_location(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.selecting_location()
        }
        fn selecting_direction(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.selecting_direction()
        }
        fn spectating_client(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.spectating_client()
        }
        fn weapon_name(&self) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.weapon_name()
        }
        fn emp_jammed(&self) -> Result<i32, hud_iw4::ExprError> {
            self.$field.emp_jammed()
        }
        fn radar_jam_intensity(&self) -> Result<f32, hud_iw4::ExprError> {
            self.$field.radar_jam_intensity()
        }
    };
}

macro_rules! delegate_expr_methods {
    ($field:ident; $($m:ident),* $(,)?) => {
        $(crate::expr_host::delegate_expr_method!($field, $m);)*
    };
}

macro_rules! delegate_expr_method {
    ($field:ident, static_dvar_int) => {
        fn static_dvar_int(&self, index: i32) -> Result<i32, hud_iw4::ExprError> {
            self.dvar_int(self.$field.static_dvar_name(index)?)
        }
    };
    ($field:ident, team_field) => {
        fn team_field(&self, f: &str) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.team_field(f)
        }
    };
    ($field:ident, player_field) => {
        fn player_field(&self, f: &str) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.player_field(f)
        }
    };
    ($field:ident, other_team_field) => {
        fn other_team_field(&self, f: &str) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.other_team_field(f)
        }
    };
    ($field:ident, local_var_string) => {
        fn local_var_string(&self, n: &str) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.local_var_string(n)
        }
    };
    ($field:ident, local_var_int) => {
        fn local_var_int(&self, n: &str) -> Result<i32, hud_iw4::ExprError> {
            self.$field.local_var_int(n)
        }
    };
    ($field:ident, gametype_name) => {
        fn gametype_name(&self) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.gametype_name()
        }
    };
    ($field:ident, table_lookup) => {
        fn table_lookup(
            &self,
            t: &str,
            c0: i32,
            k: &str,
            rc: i32,
        ) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.table_lookup(t, c0, k, rc)
        }
    };
    ($field:ident, table_lookup_by_row) => {
        fn table_lookup_by_row(
            &self,
            t: &str,
            r: i32,
            c: i32,
        ) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.table_lookup_by_row(t, r, c)
        }
    };
    ($field:ident, get_perk) => {
        fn get_perk(&self, n: &str) -> Result<hud_iw4::Operand, hud_iw4::ExprError> {
            self.$field.get_perk(n)
        }
    };
}

pub(crate) use {delegate_expr_base, delegate_expr_method, delegate_expr_methods};
