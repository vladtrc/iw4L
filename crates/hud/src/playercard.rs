use std::collections::HashMap;

use asset_game::MenuCatalog;
use hud_iw4::{
    ExprError, ExprHost, Operand, PLAYER_CARD_SCRIPT_SLOT_COUNT, PLAYERCARD_KILLED_BY_MENU,
    PLAYERCARD_YOU_KILLED_MENU, PlayerCardData, player_cards_set_script_slot, script_menu_name,
    ui_run_op_get_player_card_info,
};
use net::PresentedSnapshot;

use crate::chrome::{
    ChromeAssets, ChromeFrame, ChromeMenuAnim, execute_chrome_menu_with_anim, missing_image_reason,
    tessellate_with_catalog, warn_script_leftover, warn_vis_errors,
};
use crate::expr_host::{
    HudExprContext, delegate_expr_base, delegate_expr_methods, match_game_ended,
};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess};
use crate::scorebar::milliseconds;

#[derive(Default)]
pub(crate) struct UiLocalVars {
    ints: HashMap<String, i32>,
    strings: HashMap<String, String>,
}

#[derive(Default)]
pub(crate) struct FrontendLocalVars(pub UiLocalVars);

impl UiLocalVars {
    pub(crate) fn set_int(&mut self, name: &str, value: i32) {
        self.strings.remove(name);
        self.ints.insert(name.to_owned(), value);
    }

    pub(crate) fn set_string(&mut self, name: &str, value: String) {
        self.strings.insert(name.to_owned(), value);
    }

    pub(crate) fn set_float(&mut self, name: &str, value: f32) {
        self.ints.insert(name.to_owned(), value as i32);
        self.strings.insert(name.to_owned(), format!("{value}"));
    }

    pub(crate) fn int(&self, name: &str) -> i32 {
        self.ints.get(name).copied().unwrap_or(0)
    }

    pub(crate) fn string(&self, name: &str) -> String {
        if let Some(s) = self.strings.get(name) {
            return s.clone();
        }
        self.ints
            .get(name)
            .map(|v| v.to_string())
            .unwrap_or(String::new())
    }
}

#[derive(Default)]
pub(crate) struct PlayerCardCache {
    slots: [PlayerCardData; PLAYER_CARD_SCRIPT_SLOT_COUNT],
    broadcast: Option<(hud_iw4::SplashSlot, String)>,
}

impl PlayerCardCache {
    fn set(&mut self, slot: i32, data: PlayerCardData) {
        if let Some(row) = self.slots.get_mut(slot as usize) {
            *row = data;
        }
    }

    fn get(&self, slot: i32) -> Option<&PlayerCardData> {
        self.slots.get(slot as usize)
    }
}

#[derive(Clone, Copy)]
struct PlayerCardExprHost<'a> {
    ctx: HudExprContext<'a>,
    cache: &'a PlayerCardCache,
}

impl ExprHost for PlayerCardExprHost<'_> {
    delegate_expr_base!(ctx);
    delegate_expr_methods!(
        ctx;
        team_field,
        player_field,
        other_team_field,
        local_var_string,
        local_var_int,
        gametype_name,
        table_lookup,
        table_lookup_by_row,
        get_perk,
    );

    fn static_dvar_int(&self, index: i32) -> Result<i32, ExprError> {
        if let Ok(name) = self.ctx.static_dvar_name(index) {
            return self.dvar_int(name);
        }
        match index {
            4 => Ok(0),
            _ => Err(ExprError::Host("static dvar")),
        }
    }

    fn dvar_int(&self, name: &str) -> Result<i32, ExprError> {
        if let Ok(value) = self.ctx.dvar_int(name) {
            return Ok(value);
        }
        if name.eq_ignore_ascii_case("hiDef") {
            Ok(1)
        } else if name.eq_ignore_ascii_case("ui_hide_playercards") {
            Ok(0)
        } else {
            Err(ExprError::Host("dvarint"))
        }
    }

    fn player_card_info(&self, field: i32, lookup: i32, slot: i32) -> Result<Operand, ExprError> {
        if lookup != 0 {
            return Err(ExprError::Host("playercard lookup"));
        }
        let default = PlayerCardData::default();
        Ok(ui_run_op_get_player_card_info(
            self.cache.get(slot).unwrap_or(&default),
            field,
        ))
    }

    fn splash_description(&self, slot: i32) -> Result<Operand, ExprError> {
        if slot != 1 {
            return Err(ExprError::Host("playercard splash slot"));
        }
        Ok(Operand::Str(
            self.cache
                .broadcast
                .as_ref()
                .map(|(_, description)| description.clone())
                .unwrap_or_default(),
        ))
    }
}

fn apply_card_slots(
    slots: &mut Vec<net::SvcCardSlotCmd>,
    cache: &mut PlayerCardCache,
    presented: &PresentedSnapshot,
    cg_time: i32,
) {
    for cmd in slots.drain(..) {
        let data = presented
            .snapshot()
            .and_then(|s| s.meta.for_client(sim::ClientId(cmd.client)))
            .map(|meta| {
                player_cards_set_script_slot(
                    cg_time,
                    hud_iw4::PlayerCardProfile {
                        name: &meta.name,
                        team: meta.client_state_team,
                        rank: meta.rank,
                        prestige: meta.prestige,
                        icon: meta.player_card_icon,
                        title: meta.player_card_title,
                        nameplate: meta.player_card_nameplate,
                    },
                )
            })
            .unwrap_or_else(PlayerCardData::default);
        cache.set(cmd.slot, data);
    }
}

fn apply_open_menus(
    menus: &mut Vec<net::SvcOpenMenuCmd>,
    local_vars: &mut UiLocalVars,
    catalog: Option<&MenuCatalog>,
    exprs: &mut crate::expr_cache::MenuExprCache,
    ms: i32,
) {
    let host = HudExprContext {
        ms,
        empty_perk: true,
        ..Default::default()
    };
    for cmd in menus.drain(..) {
        let Some(name) = script_menu_name(cmd.cs_index) else {
            continue;
        };
        let Some(menu) = catalog.and_then(|c| c.get(name)) else {
            continue;
        };
        for lv in &menu.on_open_local_vars {
            match lv.kind {
                3 | 4 => {
                    if let Ok(value) = exprs.evaluate(&lv.expr, &host) {
                        local_vars.set_int(&lv.name, operand_int(&value));
                    }
                }
                5 => {
                    if let Ok(value) = exprs.evaluate_float(&lv.expr, &host) {
                        local_vars.set_int(&lv.name, value as i32);
                    }
                }
                6 => {
                    if let Ok(value) = exprs.evaluate_string(&lv.expr, &host) {
                        local_vars.set_string(&lv.name, value);
                    }
                }
                _ => {}
            }
        }
    }
}

fn operand_int(value: &Operand) -> i32 {
    match value {
        Operand::Int(v) => *v,
        Operand::Float(v) => *v as i32,
        Operand::Str(s) => s.parse().unwrap_or(0),
    }
}

pub(crate) fn update_playercard(
    frame: &mut frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &mut net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    let local_vars = hud
        .ui_local_vars
        .as_mut()
        .unwrap_or(&mut hud.frontend_local_vars.0);
    let now_ms = milliseconds() as i32;
    let catalog = assets.frontend.map(|content| &content.menus);
    let localize = assets.session.map(|state| &state.strings.0);
    apply_card_slots(
        &mut net.svc_card_slots,
        &mut hud.player_card_cache,
        &net.presented,
        net.frame_clock.time(),
    );
    apply_open_menus(
        &mut net.svc_open_menus,
        local_vars,
        catalog,
        &mut hud.expr_cache,
        now_ms,
    );
    if !hud.surface.is_ready() {
        return;
    }

    for cmd in net
        .svc_hud_splashes
        .read(&mut hud.playercard_splash_cursor)
        .filter(|cmd| cmd.slot == 1)
    {
        let Some(table) = catalog.and_then(|c| c.string_table(hud_iw4::SPLASH_TABLE_NAME)) else {
            diag::warn_once!(
                Ui,
                "mp/splashTable.csv was not in the UI-zone StringTable walk"
            );
            continue;
        };
        let Some(row) = table.lookup_row(&cmd.key) else {
            diag::warn_once!(Ui, "splashTable has no row `{key}`", key = cmd.key.clone());
            continue;
        };
        let duration = hud_iw4::splash_duration_ms(table.cell(row, hud_iw4::SPLASH_COL_DURATION));
        let (_, slot) = hud_iw4::activate_splash(1, row, duration, cmd.optional, now_ms);
        let key = table
            .cell(row, hud_iw4::SPLASH_COL_DESCRIPTION)
            .trim_start_matches('@');
        let Some(description) = localize.and_then(|s| s.text(key)) else {
            diag::warn_once!(
                Ui,
                "key `{key}` has no row in the loaded language",
                key = key.to_owned()
            );
            continue;
        };
        hud.player_card_cache.broadcast = Some((
            slot,
            hud_iw4::splash_replace_optional(description, cmd.optional),
        ));
        local_vars.set_int("callout_update_time", now_ms + 1500);
        frame.ui_play_sound.push(frame::UiPlaySound {
            alias: "mp_card_slide".into(),
        });
    }
    if hud
        .player_card_cache
        .broadcast
        .as_ref()
        .is_some_and(|(slot, _)| {
            now_ms
                > slot
                    .start_ms
                    .saturating_add(slot.duration_ms)
                    .saturating_add(150)
        })
    {
        hud.player_card_cache.broadcast = None;
    }

    hud.pass.playercard = TessJob::Hide;
    let live = local_vars.int("ui_show_youKilled") != 0
        || local_vars.int("ui_show_killedBy") != 0
        || hud.player_card_cache.broadcast.is_some();
    if !live {
        return;
    }
    let Some(catalog) = catalog else {
        diag::warn_once!(Ui, "MenuCatalog is not loaded; playercard menus cannot run");
        return;
    };

    let presentation = net::LocalPresentation {
        presented: &net.presented,
        local: &net.local_present_client,
    };
    let snapshot = presentation.snapshot();
    let client = presentation.client_id();
    let own_team = snapshot
        .and_then(|s| s.meta.for_client(client))
        .map_or(0, |m| m.client_state_team);
    let base_host = PlayerCardExprHost {
        ctx: HudExprContext {
            ms: now_ms,
            in_killcam: frame.view_subject.in_killcam(),
            game_ended: Some(match_game_ended(snapshot)),
            splitscreen_zero: true,
            team: Some(own_team),
            dvars: snapshot
                .map(|s| s.meta.script_dvars(client))
                .unwrap_or_default(),
            local_vars: Some(local_vars),
            catalog: Some(catalog),
            empty_perk: true,
            ..Default::default()
        },
        cache: &hud.player_card_cache,
    };

    let mut list = crate::draw2d::Draw2dList::default();
    let mut any_menu_missing = false;
    let mut table_miss = false;
    let mut empty_paint = false;
    for menu_name in [PLAYERCARD_YOU_KILLED_MENU, PLAYERCARD_KILLED_BY_MENU]
        .into_iter()
        .chain(
            hud.player_card_cache
                .broadcast
                .as_ref()
                .map(|_| "playercard_splash"),
        )
    {
        let Some(menu) = catalog.get(menu_name) else {
            any_menu_missing = true;
            diag::warn_once!(
                Ui,
                "MenuCatalog has no `{name}`",
                name = menu_name.to_owned()
            );
            continue;
        };
        for table_name in ["mp/cardTitleTable.csv", "mp/cardIconTable.csv"] {
            if catalog.string_table(table_name).is_none() {
                table_miss = true;
                diag::warn_once!(
                    Ui,
                    "string table `{name}` was not in the UI-zone walk",
                    name = String::from(table_name)
                );
            }
        }
        let mut host = base_host;
        host.ctx.menu = Some(menu);
        let anim = match (menu_name, hud.player_card_cache.broadcast.as_ref()) {
            ("playercard_splash", Some((slot, _))) => {
                let end = slot.start_ms.saturating_add(slot.duration_ms);
                let (script, start) = if now_ms > end {
                    (&menu.on_close_request, end)
                } else {
                    (&menu.on_open, slot.start_ms)
                };
                let lerp = hud_iw4::item_run_script_lerp(script, start);
                warn_script_leftover(menu_name, &lerp.leftover);
                lerp.anim(now_ms)
            }
            _ => ChromeMenuAnim::IDENTITY,
        };
        let ChromeFrame {
            list: frame_list,
            coverage: _,
            vis_errors,
        } = execute_chrome_menu_with_anim(
            menu,
            &host,
            &hud.surface,
            ChromeAssets {
                catalog: Some(catalog),
                localize,
            },
            anim,
            &mut hud.expr_cache,
        );
        warn_vis_errors(menu_name, vis_errors);
        if frame_list.cmds.is_empty() {
            empty_paint = true;
        }
        list.cmds.extend(frame_list.cmds);
    }

    let gpu = HudGpuAccess::from_scene(scene);
    for cmd in &list.cmds {
        if hud
            .images
            .get_native(HUD_CHROME_NAMESPACE, &cmd.material, &gpu)
            .is_none()
        {
            diag::warn_once!(
                Ui,
                "playercard image `{name}` is {miss}",
                name = cmd.material.clone(),
                miss = missing_image_reason(&hud.images)
            );
        }
    }

    let quads = tessellate_with_catalog(&list, Some(catalog));
    if quads.is_empty() {
        if !any_menu_missing && !table_miss && empty_paint {
            diag::warn_once!(
                Ui,
                "`{name}` paint emitted no tess quads",
                name = String::from("playercard")
            );
        }
        return;
    }
    hud.pass.playercard = TessJob::Quads(quads);
}
