use asset_game::{MapTeamSettings, MenuDef};
use hud_iw4::{ExprError, ExprHost, Operand, ScorebarStatus, WeaponLockView};

use crate::chrome::{
    ChromeAssets, ChromeFrame, execute_chrome_menu, tessellate_with_catalog, warn_vis_errors,
};
use crate::expr_host::{
    HudExprContext, RankScores, delegate_expr_base, delegate_expr_methods, localize_template,
};
use crate::gpu_list::TessJob;
use crate::images::{HudGpuAccess, HudImageLoader};

pub(crate) fn milliseconds() -> u32 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static ORIGIN: OnceLock<Instant> = OnceLock::new();

    const UPTIME_BIAS_MS: u32 = 60_000;
    ORIGIN.get_or_init(Instant::now).elapsed().as_millis() as u32 + UPTIME_BIAS_MS
}

struct ScorebarExprHost<'a> {
    ctx: HudExprContext<'a>,
    score_limit: i32,
    time_limit_minutes: i32,
    icons: &'a MapTeamSettings,
    ffa_team: Option<u8>,
}

fn ffa_ui_team(ffa_team: Option<u8>) -> &'static str {
    if ffa_team == Some(1) {
        "opfor"
    } else {
        "marines"
    }
}

impl ExprHost for ScorebarExprHost<'_> {
    delegate_expr_base!(ctx);
    delegate_expr_methods!(
        ctx;
        static_dvar_int,
        team_field,
        player_field,
        other_team_field,
        gametype_name,
    );

    fn dvar_int(&self, name: &str) -> Result<i32, ExprError> {
        if let Ok(value) = self.ctx.dvar_int(name) {
            return Ok(value);
        }
        match name.to_ascii_lowercase().as_str() {
            "ui_scorelimit" => Ok(self.score_limit),
            "ui_timelimit" => Ok(self.time_limit_minutes),
            "ui_halftime" | "ui_overtime" | "g_hardcore" | "ui_bomb_timer" => Ok(0),
            "ui_bombtimer_a" | "ui_bombtimer_b" => Ok(-1),
            _ => Err(ExprError::Host("scorebar dvarint")),
        }
    }

    fn localize_string(&self, args: &[Operand]) -> Result<String, ExprError> {
        localize_template(self.ctx.localize, args, true)
    }

    fn static_dvar_string(&self, index: i32) -> Result<String, ExprError> {
        let name = self.ctx.static_dvar_name(index)?;
        if name.eq_ignore_ascii_case("g_TeamIcon_Allies") {
            self.icons
                .allies
                .as_ref()
                .map(asset_core::AssetKey::display)
                .ok_or(ExprError::Host("g_TeamIcon_Allies"))
        } else if name.eq_ignore_ascii_case("g_TeamIcon_Axis") {
            self.icons
                .axis
                .as_ref()
                .map(asset_core::AssetKey::display)
                .ok_or(ExprError::Host("g_TeamIcon_Axis"))
        } else if name.eq_ignore_ascii_case("ui_danger_team") {
            Ok(String::new())
        } else {
            Err(ExprError::Host("static dvar string"))
        }
    }

    fn local_var_string(&self, name: &str) -> Result<Operand, ExprError> {
        if name.eq_ignore_ascii_case("ui_team") {
            let hosted = self
                .ctx
                .local_vars
                .map_or_else(String::new, |lv| lv.string(name));
            if !hosted.is_empty() {
                return Ok(Operand::Str(hosted));
            }
            return Ok(Operand::Str(ffa_ui_team(self.ffa_team).to_owned()));
        }
        self.ctx.local_var_string(name)
    }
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
    host: &ScorebarExprHost<'_>,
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

pub(crate) fn update_scorebar(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    if !hud.surface.is_ready() {
        return;
    }
    hud.pass.scorebar = TessJob::Hide;
    if frame.view_subject.in_killcam() {
        return;
    }
    let presentation = net.local_presentation();
    let Some(snap) = presentation.snapshot() else {
        return;
    };
    if snap.meta.objectives.campaign_mode {
        return;
    }
    let client = presentation.client_id();
    let Some(local_meta) = snap.meta.for_client(client) else {
        return;
    };
    let catalog = assets.frontend.map(|content| &content.menus);
    let Some(menu) = catalog.and_then(|c| c.get("scorebar_hd")) else {
        diag::warn_once!(Ui, "MenuCatalog is not loaded; scorebar visExp cannot run");
        return;
    };
    let Some(teams) = assets.session.map(|state| &state.teams) else {
        return;
    };

    let mut rank_scores = [0i32; 18];
    rank_scores[0] = local_meta.score;
    let mut n_ranks = 1usize;
    for (id, meta) in &snap.meta.clients {
        if *id != client && n_ranks < rank_scores.len() {
            rank_scores[n_ranks] = meta.score;
            n_ranks += 1;
        }
    }
    rank_scores[..n_ranks].sort_unstable_by(|a, b| b.cmp(a));
    let rank1 = rank_scores[0];
    let rank2 = if n_ranks > 1 { rank_scores[1] } else { 0 };

    let now_ms = snap.tick.0.saturating_mul(sim::MATCH_TICK_MS) as i32;
    let remaining_s = snap.meta.objectives.time_left_ms(now_ms).div_euclid(1000);
    let local_vars = hud
        .ui_local_vars
        .as_ref()
        .unwrap_or(&hud.frontend_local_vars.0);
    let vis = crate::weaponbar::HudPlayerVisInput {
        input: Some(&frame.hud_input_view),
        weapons: assets.weapons,
        cg_clock: &net.frame_clock,
    }
    .read(presentation.presented, client);
    let localize = assets.session.map(|state| &state.strings.0);
    let team = local_meta.client_state_team;
    let team_scores = snap.meta.objectives.scores;

    let host = ScorebarExprHost {
        ctx: HudExprContext {
            ms: milliseconds() as i32,
            menu: Some(menu),
            localize,
            dvars: snap.meta.script_dvars(client),
            local_vars: Some(local_vars),
            kind: Some(snap.meta.kind),
            team: Some(team),
            team_scores,
            other_team_score: Some(team_scores[if team == 1 { 2 } else { 1 }]),
            player_score: Some(local_meta.score),
            time_left: Some(remaining_s),
            rank_scores: RankScores::TopTwo(rank1, rank2),
            weapon_lock: Some(WeaponLockView {
                ads_javelin: vis.ads_javelin,
                ..WeaponLockView::default()
            }),
            weapon_script: Some(&vis.weapon_script),
            game_ended: Some(vis.game_ended),
            splitscreen_zero: true,
            ui_active: vis.ui_active,
            missilecam: vis.missilecam,
            emp_jammed: vis.emp_jammed,
            flashbanged: Some(i32::from(vis.flashbanged)),
            ..Default::default()
        },
        score_limit: snap.meta.score_limit,
        time_limit_minutes: (snap.meta.time_limit_ms / 60_000) as i32,
        icons: &teams.0,
        ffa_team: local_meta.ffa_team,
    };

    if let Err((item, err)) = eval_scorebar_status(menu, &host, &mut hud.expr_cache) {
        diag::warn_once!(
            Ui,
            "{menu}[{item}] visExp: {err}",
            menu = "scorebar_hd".to_owned(),
            err = err.clone()
        );
    }

    let ChromeFrame {
        mut list,
        coverage: _,
        vis_errors,
    } = execute_chrome_menu(
        menu,
        &host,
        &hud.surface,
        ChromeAssets { catalog, localize },
        &mut hud.expr_cache,
    );
    warn_vis_errors(&menu.name, vis_errors);

    let mut hud_images = HudImageLoader {
        cache: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
    };
    for cmd in &mut list.cmds {
        if let Some(icon) = [teams.0.allies.as_ref(), teams.0.axis.as_ref()]
            .into_iter()
            .flatten()
            .find(|icon| asset_game::team_icon_alias(cmd.material_namespace, &cmd.material, icon))
        {
            cmd.material.clone_from(&icon.name);
        }
        let _ = hud_images.load(cmd.material_namespace, &cmd.material);
    }
    let quads = tessellate_with_catalog(&list, catalog);
    if !quads.is_empty() {
        hud.pass.scorebar = TessJob::Quads(quads);
    }
}
