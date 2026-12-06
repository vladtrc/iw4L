use std::collections::HashMap;

use asset_game::{MapTeamSettings, MenuDef};
use hud_iw4::{ExprHost, Operand, ScorebarStatus, scorebar_gametype_loc_key};

use crate::chrome::{ChromeAssets, ChromeFrame, execute_chrome_menu};
use crate::draw2d::{Draw2dOp, tessellate_fonts};
use crate::gpu_list::{HudTessPass, TessJob};
use crate::images::{HudGpuAccess, HudImageLoader};
use crate::playercard::UiLocalVars;

pub(crate) fn milliseconds() -> u32 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ORIGIN: OnceLock<Instant> = OnceLock::new();

    const UPTIME_BIAS_MS: u32 = 60_000;
    ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u32 + UPTIME_BIAS_MS
}

struct ScorebarExprHost<'a> {
    ms: i32,
    player_score: i32,
    rank1: i32,
    rank2: i32,
    time_left: i32,
    dvars: sim::ScriptDvars<'a>,
    time_limit_minutes: i32,
    localize: Option<&'a asset_game::LocalizeCatalog>,
    score_limit: i32,
    kind: gamemode_iw4::GameModeKind,
    client_state_team: i32,
    team_scores: [i32; 3],
    ffa_team: Option<u8>,
    menu: &'a MenuDef,
    icons: &'a MapTeamSettings,
    local_vars: &'a UiLocalVars,
    vis: crate::weaponbar::HudPlayerVis,
}

fn ffa_ui_team(ffa_team: Option<u8>) -> &'static str {
    if ffa_team == Some(1) {
        "opfor"
    } else {
        "marines"
    }
}

impl ExprHost for ScorebarExprHost<'_> {
    fn milliseconds(&self) -> i32 {
        self.ms
    }
    fn static_dvar_int(&self, index: i32) -> Result<i32, hud_iw4::ExprError> {
        let name = self
            .menu
            .static_dvar_name(index)
            .ok_or(hud_iw4::ExprError::Host("scorebar static dvar name"))?;
        self.dvar_int(name)
    }
    fn ui_active(&self) -> Result<i32, hud_iw4::ExprError> {
        Ok(i32::from(self.vis.ui_active))
    }
    fn flashbanged(&self) -> Result<i32, hud_iw4::ExprError> {
        Ok(i32::from(self.vis.flashbanged))
    }
    fn weapon_name(&self) -> Result<Operand, hud_iw4::ExprError> {
        Ok(Operand::Str(self.vis.weapon_script.clone()))
    }
    fn weapon_lock(&self) -> Result<hud_iw4::WeaponLockView, hud_iw4::ExprError> {
        Ok(hud_iw4::WeaponLockView {
            ads_javelin: self.vis.ads_javelin,
            ..hud_iw4::WeaponLockView::default()
        })
    }
    fn missilecam(&self) -> Result<i32, hud_iw4::ExprError> {
        Ok(i32::from(self.vis.missilecam))
    }
    fn emp_jammed(&self) -> Result<i32, hud_iw4::ExprError> {
        Ok(i32::from(self.vis.emp_jammed))
    }
    fn dvar_int(&self, name: &str) -> Result<i32, hud_iw4::ExprError> {
        if let Some(value) = self.dvars.int(name) {
            return Ok(value);
        }
        match name.to_ascii_lowercase().as_str() {
            "ui_scorelimit" => Ok(self.score_limit),
            "ui_timelimit" => Ok(self.time_limit_minutes),
            "ui_halftime" | "ui_overtime" | "splitscreen" | "g_hardcore" => Ok(0),
            "scr_gameended" => Ok(i32::from(self.vis.game_ended)),
            "ui_bomb_timer" => Ok(0),
            "ui_bombtimer_a" | "ui_bombtimer_b" => Ok(-1),
            _ => Err(hud_iw4::ExprError::Host("scorebar dvarint")),
        }
    }
    fn localize_string(&self, args: &[Operand]) -> Result<String, hud_iw4::ExprError> {
        let Some(Operand::Str(key)) = args.first() else {
            return Err(hud_iw4::ExprError::Host("locstring template"));
        };
        let template = self
            .localize
            .and_then(|l| l.text(key.trim_start_matches('@')))
            .ok_or(hud_iw4::ExprError::Host("locstring localization"))?;
        let values = args[1..]
            .iter()
            .map(|arg| match arg {
                Operand::Int(v) => Ok(v.to_string()),
                Operand::Float(v) => Ok(format!("{v}")),
                _ => Err(hud_iw4::ExprError::Host("locstring non-numeric insertion")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = String::new();
        let mut rest = template;
        while let Some(at) = rest.find("&&") {
            out.push_str(&rest[..at]);
            let tail = &rest[at + 2..];
            let digit = tail.as_bytes().first().copied();
            if let Some(digit @ b'1'..=b'9') = digit {
                let value = values
                    .get((digit - b'1') as usize)
                    .ok_or(hud_iw4::ExprError::Host("locstring missing insertion"))?;
                out.push_str(value);
                rest = &tail[1..];
            } else {
                out.push_str("&&");
                rest = tail;
            }
        }
        out.push_str(rest);
        Ok(out)
    }
    fn static_dvar_string(&self, index: i32) -> Result<String, hud_iw4::ExprError> {
        let name = self
            .menu
            .static_dvar_name(index)
            .ok_or(hud_iw4::ExprError::Host("static dvar string"))?;
        if name.eq_ignore_ascii_case("g_TeamIcon_Allies") {
            self.icons
                .allies
                .as_ref()
                .map(asset_core::AssetKey::display)
                .ok_or(hud_iw4::ExprError::Host("g_TeamIcon_Allies"))
        } else if name.eq_ignore_ascii_case("g_TeamIcon_Axis") {
            self.icons
                .axis
                .as_ref()
                .map(asset_core::AssetKey::display)
                .ok_or(hud_iw4::ExprError::Host("g_TeamIcon_Axis"))
        } else if name.eq_ignore_ascii_case("ui_danger_team") {
            Ok(String::new())
        } else {
            Err(hud_iw4::ExprError::Host("static dvar string"))
        }
    }
    fn team_field(&self, field: &str) -> Result<Operand, hud_iw4::ExprError> {
        if field.eq_ignore_ascii_case("name") {
            Ok(Operand::Str(
                entity_iw4::get_team_name(self.client_state_team).to_owned(),
            ))
        } else if field.eq_ignore_ascii_case("score") {
            Ok(Operand::Int(
                self.team_scores
                    .get(self.client_state_team as usize)
                    .copied()
                    .unwrap_or(0),
            ))
        } else {
            Err(hud_iw4::ExprError::Host("team field"))
        }
    }
    fn player_field(&self, field: &str) -> Result<Operand, hud_iw4::ExprError> {
        if field.eq_ignore_ascii_case("score") {
            Ok(Operand::Int(self.player_score))
        } else {
            Err(hud_iw4::ExprError::Host("player field"))
        }
    }
    fn other_team_field(&self, field: &str) -> Result<Operand, hud_iw4::ExprError> {
        if field.eq_ignore_ascii_case("score") {
            Ok(Operand::Int(
                self.team_scores[if self.client_state_team == 1 { 2 } else { 1 }],
            ))
        } else {
            Err(hud_iw4::ExprError::Host("other team field"))
        }
    }
    fn local_var_string(&self, name: &str) -> Result<Operand, hud_iw4::ExprError> {
        if name.eq_ignore_ascii_case("ui_team") {
            let hosted = self.local_vars.string(name);
            if !hosted.is_empty() {
                return Ok(Operand::Str(hosted));
            }
            return Ok(Operand::Str(ffa_ui_team(self.ffa_team).to_owned()));
        }
        Ok(Operand::Str(self.local_vars.string(name)))
    }
    fn time_left(&self) -> Result<i32, hud_iw4::ExprError> {
        Ok(self.time_left)
    }
    fn score_at_rank(&self, rank: i32) -> Result<i32, hud_iw4::ExprError> {
        match rank {
            1 => Ok(self.rank1),
            2 => Ok(self.rank2),
            _ => Err(hud_iw4::ExprError::Host("score rank")),
        }
    }
    fn gametype_name(&self) -> Result<Operand, hud_iw4::ExprError> {
        gametype_display_name(self.kind, self.localize)
    }
}

pub(crate) fn gametype_display_name(
    kind: gamemode_iw4::GameModeKind,
    localize: Option<&asset_game::LocalizeCatalog>,
) -> Result<Operand, hud_iw4::ExprError> {
    let key =
        scorebar_gametype_loc_key(kind.token()).ok_or(hud_iw4::ExprError::Host("gametype loc"))?;
    let text = localize
        .and_then(|l| l.text(key))
        .ok_or(hud_iw4::ExprError::Host("gametype localization"))?;
    Ok(Operand::Str(text.to_owned()))
}

fn status_of_item(text_key: &str, text_exp: &str) -> Option<ScorebarStatus> {
    if text_key == "@MPUI_WINNING_CAPS" {
        Some(ScorebarStatus::Winning)
    } else if text_key == "@MPUI_LOSING_CAPS" {
        Some(ScorebarStatus::Losing)
    } else if text_key == "@MPUI_TIED_CAPS" {
        Some(ScorebarStatus::Tied)
    } else if text_exp.contains("op 85") {
        Some(ScorebarStatus::Gametype)
    } else {
        None
    }
}

fn eval_scorebar_status(
    menu: &MenuDef,
    host: &ScorebarExprHost,
    exprs: &mut crate::expr_cache::MenuExprCache,
) -> Result<Option<(ScorebarStatus, usize)>, (usize, String)> {
    let mut found = None;
    for (i, item) in menu.items.iter().enumerate() {
        let Some(status) = status_of_item(&item.text_key, &item.text_exp) else {
            continue;
        };
        match exprs.is_true(&item.vis_exp, host) {
            Ok(true) => found = Some((status, i)),
            Ok(false) => {}
            Err(err) => return Err((i, format!("{err:?}"))),
        }
    }
    Ok(found)
}

pub(crate) struct ScorebarRenderer<'w> {
    catalog: Option<&'w assets::FrontendContent>,
    session: Option<&'w assets::SessionPresentation>,
    hud_images: HudImageLoader<'w>,
    exprs: &'w mut crate::expr_cache::MenuExprCache,
    pass: &'w mut HudTessPass,
}

impl ScorebarRenderer<'_> {
    fn hide(&mut self) {
        self.pass.scorebar = TessJob::Hide;
    }

    fn update(
        &mut self,
        surface: &crate::surface::Hud2dSurface,
        presentation: net::LocalPresentation<'_>,
        local_vars: &UiLocalVars,
        view: Option<&frame::ViewSubject>,
        vis_input: crate::weaponbar::HudPlayerVisInput<'_>,
    ) {
        if !surface.is_ready() {
            return;
        }
        if view.is_some_and(|v| v.in_killcam()) {
            self.hide();
            return;
        }
        let Some(snap) = presentation.snapshot() else {
            self.hide();
            return;
        };
        if snap.meta.objectives.campaign_mode {
            self.hide();
            return;
        }
        let Some(local_meta) = snap.meta.for_client(presentation.client_id()) else {
            self.hide();
            return;
        };

        let mut others = [0i32; 18];
        let mut n_others = 0usize;
        for (id, meta) in &snap.meta.clients {
            if *id == presentation.client_id() {
                continue;
            }
            if n_others < others.len() {
                others[n_others] = meta.score;
                n_others += 1;
            }
        }
        let now_ms = snap.tick.0.saturating_mul(sim::MATCH_TICK_MS) as i32;
        let remaining_s = snap.meta.objectives.time_left_ms(now_ms).div_euclid(1000);
        let sys_ms = milliseconds();

        let mut rank_scores = [0i32; 18];
        rank_scores[0] = local_meta.score;
        let mut n_ranks = 1usize;
        for s in others[..n_others].iter() {
            if n_ranks < rank_scores.len() {
                rank_scores[n_ranks] = *s;
                n_ranks += 1;
            }
        }
        rank_scores[..n_ranks].sort_unstable_by(|a, b| b.cmp(a));
        let rank1 = rank_scores[0];
        let rank2 = if n_ranks > 1 { rank_scores[1] } else { 0 };

        let Some(menu) = self
            .catalog
            .map(|content| &content.menus)
            .and_then(|c| c.get("scorebar_hd"))
        else {
            diag::warn_once!(Ui, "MenuCatalog is not loaded; scorebar visExp cannot run");
            self.hide();
            return;
        };
        let Some(teams) = self.session.map(|state| &state.teams) else {
            self.hide();
            return;
        };
        let host = ScorebarExprHost {
            ms: sys_ms as i32,
            player_score: local_meta.score,
            rank1,
            rank2,
            time_left: remaining_s,
            dvars: snap.meta.script_dvars(presentation.client_id()),
            time_limit_minutes: (snap.meta.time_limit_ms / 60_000) as i32,
            localize: self.session.map(|state| &state.strings).map(|s| &s.0),
            score_limit: snap.meta.score_limit,
            kind: snap.meta.kind,
            client_state_team: local_meta.client_state_team,
            team_scores: snap.meta.objectives.scores,
            ffa_team: local_meta.ffa_team,
            menu,
            icons: &teams.0,
            local_vars,
            vis: vis_input.read(presentation.presented, presentation.client_id()),
        };

        match eval_scorebar_status(menu, &host, self.exprs) {
            Ok(_) => {}
            Err((item, err)) => {
                diag::warn_once!(
                    Ui,
                    "{menu}[{item}] visExp: {err}",
                    menu = "scorebar_hd".to_owned(),
                    err = err.clone()
                );
            }
        }

        let ChromeFrame {
            mut list,
            coverage: _,
            vis_errors,
        } = execute_chrome_menu(
            menu,
            &host,
            surface,
            ChromeAssets {
                catalog: self.catalog.map(|content| &content.menus),
                localize: self.session.map(|state| &state.strings).map(|s| &s.0),
            },
            self.exprs,
        );
        for (item, err) in vis_errors {
            diag::warn_once!(
                Ui,
                "{menu}[{item}] expression: {err}",
                menu = menu.name.clone()
            );
        }
        let mut fonts: HashMap<String, &asset_game::FontDef> = HashMap::new();
        for cmd in &mut list.cmds {
            if let Some(icon) = [teams.0.allies.as_ref(), teams.0.axis.as_ref()]
                .into_iter()
                .flatten()
                .find(|icon| {
                    asset_game::team_icon_alias(cmd.material_namespace, &cmd.material, icon)
                })
            {
                cmd.material.clone_from(&icon.name);
            }
            let _ = self.hud_images.load(cmd.material_namespace, &cmd.material);
        }
        if let Some(cat) = self.catalog.map(|content| &content.menus) {
            for cmd in &list.cmds {
                if let Draw2dOp::TextRun { font, .. } = &cmd.op {
                    if fonts.contains_key(font) {
                        continue;
                    }
                    if let Some(def) = cat.font(font) {
                        fonts.insert(font.clone(), def);
                    }
                }
            }
        }
        let (quads, _) = tessellate_fonts(&list, &fonts);
        if quads.is_empty() {
            self.hide();
            return;
        }
        self.pass.scorebar = TessJob::Quads(quads);
    }
}

pub(crate) fn update_scorebar(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    let local_vars = hud
        .ui_local_vars
        .as_ref()
        .unwrap_or(&hud.frontend_local_vars.0);
    let vis_input = crate::weaponbar::HudPlayerVisInput {
        input: Some(&frame.hud_input_view),
        weapons: assets.weapons,
        cg_clock: &net.frame_clock,
    };
    let mut renderer = ScorebarRenderer {
        catalog: assets.frontend,
        session: assets.session,
        hud_images: HudImageLoader {
            cache: &mut hud.images,
            gpu: HudGpuAccess::from_scene(scene),
        },
        exprs: &mut hud.expr_cache,
        pass: &mut hud.pass,
    };
    renderer.update(
        &hud.surface,
        net.local_presentation(),
        local_vars,
        Some(&frame.view_subject),
        vis_input,
    );
}
