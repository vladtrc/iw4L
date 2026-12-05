use std::collections::HashMap;

use asset_game::{CapturedStringTable, MenuCatalog};
use hud_iw4::{
    ExprError, ExprHost, Operand, PLAYER_CARD_SCRIPT_SLOT_COUNT, PLAYERCARD_KILLED_BY_MENU,
    PLAYERCARD_YOU_KILLED_MENU, PlayerCardData, player_cards_set_script_slot, script_menu_name,
    ui_run_op_get_player_card_info,
};
use net::{FrameClock, PresentedSnapshot};

use crate::chrome::{ChromeAssets, ChromeFrame, ChromeMenuAnim, execute_chrome_menu_with_anim};
use crate::draw2d::{Draw2dOp, tessellate_fonts};
use crate::gpu_list::{HudTessPass, TessJob};
use crate::images::{HudGpuAccess, HudImages};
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

pub(crate) struct PlayerCardCache {
    slots: [PlayerCardData; PLAYER_CARD_SCRIPT_SLOT_COUNT],
    broadcast: Option<(hud_iw4::SplashSlot, String)>,
}

impl Default for PlayerCardCache {
    fn default() -> Self {
        Self {
            broadcast: None,
            slots: core::array::from_fn(|_| PlayerCardData::default()),
        }
    }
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
    menu: Option<&'a asset_game::MenuDef>,
    ms: i32,
    in_killcam: bool,
    game_ended: bool,
    own_team: i32,
    dvars: sim::ScriptDvars<'a>,
    local_vars: &'a UiLocalVars,
    cache: &'a PlayerCardCache,
    catalog: Option<&'a MenuCatalog>,
}

impl PlayerCardExprHost<'_> {
    fn table(&self, name: &str) -> Option<&CapturedStringTable> {
        self.catalog.and_then(|c| c.string_table(name))
    }
}

impl ExprHost for PlayerCardExprHost<'_> {
    fn milliseconds(&self) -> i32 {
        self.ms
    }
    fn static_dvar_int(&self, index: i32) -> Result<i32, ExprError> {
        if let Some(name) = self.menu.and_then(|menu| menu.static_dvar_name(index)) {
            return self.dvar_int(name);
        }
        match index {
            4 => Ok(0),
            _ => Err(ExprError::Host("static dvar")),
        }
    }
    fn team_field(&self, field: &str) -> Result<Operand, ExprError> {
        if field.eq_ignore_ascii_case("name") {
            Ok(Operand::Str(
                entity_iw4::get_team_name(self.own_team).to_owned(),
            ))
        } else if field.eq_ignore_ascii_case("team") {
            Ok(Operand::Int(self.own_team))
        } else if field.eq_ignore_ascii_case("score") {
            Ok(Operand::Int(0))
        } else {
            Err(ExprError::Host("team field"))
        }
    }
    fn player_field(&self, _field: &str) -> Result<Operand, ExprError> {
        Err(ExprError::Host("player field"))
    }
    fn other_team_field(&self, _field: &str) -> Result<Operand, ExprError> {
        Err(ExprError::Host("other team field"))
    }
    fn local_var_string(&self, name: &str) -> Result<Operand, ExprError> {
        Ok(Operand::Str(self.local_vars.string(name)))
    }
    fn local_var_int(&self, name: &str) -> Result<i32, ExprError> {
        Ok(self.local_vars.int(name))
    }
    fn time_left(&self) -> Result<i32, ExprError> {
        Err(ExprError::Host("timeleft"))
    }
    fn score_at_rank(&self, _rank: i32) -> Result<i32, ExprError> {
        Err(ExprError::Host("score"))
    }
    fn gametype_name(&self) -> Result<Operand, ExprError> {
        Err(ExprError::Host("gametype"))
    }
    fn weapon_lock(&self) -> Result<hud_iw4::WeaponLockView, ExprError> {
        Err(ExprError::Host("weapon lock"))
    }
    fn dvar_int(&self, name: &str) -> Result<i32, ExprError> {
        if let Some(value) = self.dvars.int(name) {
            return Ok(value);
        }
        if name.eq_ignore_ascii_case("hiDef") {
            return Ok(1);
        }
        if name.eq_ignore_ascii_case("scr_gameended") {
            return Ok(i32::from(self.game_ended));
        }
        if ["ui_hide_playercards", "splitscreen"]
            .iter()
            .any(|dvar| name.eq_ignore_ascii_case(dvar))
        {
            Ok(0)
        } else {
            Err(ExprError::Host("dvarint"))
        }
    }
    fn table_lookup(
        &self,
        table: &str,
        col0: i32,
        key: &str,
        result_col: i32,
    ) -> Result<Operand, ExprError> {
        let Some(t) = self.table(table) else {
            return Ok(Operand::Str(String::new()));
        };
        match t.lookup_row_in_col(col0, key) {
            Some(row) => Ok(Operand::Str(String::from(t.cell(row, result_col)))),
            None => Ok(Operand::Str(String::new())),
        }
    }
    fn table_lookup_by_row(&self, table: &str, row: i32, col: i32) -> Result<Operand, ExprError> {
        let Some(t) = self.table(table) else {
            return Ok(Operand::Str(String::new()));
        };
        Ok(Operand::Str(String::from(t.cell(row, col))))
    }
    fn player_card_info(&self, field: i32, lookup: i32, slot: i32) -> Result<Operand, ExprError> {
        if lookup != 0 {
            return Err(ExprError::Host("playercard lookup"));
        }
        let Some(data) = self.cache.get(slot) else {
            return Ok(ui_run_op_get_player_card_info(
                &PlayerCardData::default(),
                field,
            ));
        };
        Ok(ui_run_op_get_player_card_info(data, field))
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
                .unwrap_or(String::new()),
        ))
    }
    fn get_perk(&self, _name: &str) -> Result<Operand, ExprError> {
        Ok(Operand::Str(String::new()))
    }
    fn in_killcam(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.in_killcam))
    }
}

struct OpenMenuHost {
    ms: i32,
}

impl ExprHost for OpenMenuHost {
    fn milliseconds(&self) -> i32 {
        self.ms
    }
    fn static_dvar_int(&self, _index: i32) -> Result<i32, ExprError> {
        Err(ExprError::Host("static dvar"))
    }
    fn team_field(&self, _field: &str) -> Result<Operand, ExprError> {
        Err(ExprError::Host("team field"))
    }
    fn player_field(&self, _field: &str) -> Result<Operand, ExprError> {
        Err(ExprError::Host("player field"))
    }
    fn other_team_field(&self, _field: &str) -> Result<Operand, ExprError> {
        Err(ExprError::Host("other team field"))
    }
    fn local_var_string(&self, _name: &str) -> Result<Operand, ExprError> {
        Ok(Operand::Str(String::new()))
    }
    fn time_left(&self) -> Result<i32, ExprError> {
        Err(ExprError::Host("timeleft"))
    }
    fn score_at_rank(&self, _rank: i32) -> Result<i32, ExprError> {
        Err(ExprError::Host("score"))
    }
    fn gametype_name(&self) -> Result<Operand, ExprError> {
        Err(ExprError::Host("gametype"))
    }
    fn weapon_lock(&self) -> Result<hud_iw4::WeaponLockView, ExprError> {
        Err(ExprError::Host("weapon lock"))
    }
    fn get_perk(&self, _name: &str) -> Result<Operand, ExprError> {
        Ok(Operand::Str(String::new()))
    }
}

fn apply_card_slots(
    slots: &frame::EventJournal<net::SvcCardSlotCmd>,
    cursor: &mut frame::JournalCursor,
    cache: &mut PlayerCardCache,
    presented: &PresentedSnapshot,
    cg_time: i32,
) {
    for cmd in slots.read(cursor) {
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
    menus: &frame::EventJournal<net::SvcOpenMenuCmd>,
    cursor: &mut frame::JournalCursor,
    local_vars: &mut UiLocalVars,
    catalog: Option<&MenuCatalog>,
    exprs: &mut crate::expr_cache::MenuExprCache,
    ms: i32,
) {
    let host = OpenMenuHost { ms };
    for cmd in menus.read(cursor) {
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

pub(crate) struct PlayerCardMessages<'w> {
    card_slots: &'w frame::EventJournal<net::SvcCardSlotCmd>,
    card_slots_cursor: &'w mut frame::JournalCursor,
    splashes: &'w frame::EventJournal<net::SvcHudSplash>,
    splashes_cursor: &'w mut frame::JournalCursor,
    open_menus: &'w frame::EventJournal<net::SvcOpenMenuCmd>,
    open_menus_cursor: &'w mut frame::JournalCursor,
    sound: &'w mut frame::UiQueue<frame::UiPlaySound>,
}

pub(crate) struct PlayerCardDisplay<'w> {
    catalog: Option<&'w assets::FrontendContent>,
    strings: Option<&'w assets::SessionPresentation>,
    hud_images: &'w mut HudImages,
    gpu: HudGpuAccess<'w>,
    pass: &'w mut HudTessPass,
    exprs: &'w mut crate::expr_cache::MenuExprCache,
    cg_clock: &'w FrameClock,
}

impl PlayerCardDisplay<'_> {
    fn hide(&mut self) {
        self.pass.playercard = TessJob::Hide;
    }

    fn update(
        &mut self,
        surface: &crate::surface::Hud2dSurface,
        cache: &mut PlayerCardCache,
        local_vars: &mut UiLocalVars,
        mut messages: PlayerCardMessages<'_>,
        presentation: net::LocalPresentation<'_>,
        view: Option<&frame::ViewSubject>,
    ) {
        if !surface.is_ready() {
            return;
        }
        let now_ms = milliseconds() as i32;
        apply_card_slots(
            messages.card_slots,
            messages.card_slots_cursor,
            cache,
            presentation.presented,
            self.cg_clock.time(),
        );
        apply_open_menus(
            messages.open_menus,
            messages.open_menus_cursor,
            local_vars,
            self.catalog.map(|content| &content.menus),
            self.exprs,
            now_ms,
        );

        for cmd in messages
            .splashes
            .read(messages.splashes_cursor)
            .filter(|cmd| cmd.slot == 1)
        {
            let Some(table) = self
                .catalog
                .map(|content| &content.menus)
                .and_then(|c| c.string_table(hud_iw4::SPLASH_TABLE_NAME))
            else {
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
            let duration =
                hud_iw4::splash_duration_ms(table.cell(row, hud_iw4::SPLASH_COL_DURATION));
            let (_, slot) = hud_iw4::activate_splash(1, row, duration, cmd.optional, now_ms);
            let key = table
                .cell(row, hud_iw4::SPLASH_COL_DESCRIPTION)
                .trim_start_matches('@');
            let Some(description) = self
                .strings
                .map(|state| &state.strings)
                .and_then(|s| s.0.text(key))
            else {
                diag::warn_once!(
                    Ui,
                    "key `{key}` has no row in the loaded language",
                    key = key.to_owned()
                );
                continue;
            };
            cache.broadcast = Some((
                slot,
                hud_iw4::splash_replace_optional(description, cmd.optional),
            ));
            local_vars.set_int("callout_update_time", now_ms + 1500);
            messages.sound.write(frame::UiPlaySoundValue {
                alias: "mp_card_slide".into(),
            });
        }
        if cache.broadcast.as_ref().is_some_and(|(slot, _)| {
            now_ms
                > slot
                    .start_ms
                    .saturating_add(slot.duration_ms)
                    .saturating_add(150)
        }) {
            cache.broadcast = None;
        }
        let live = local_vars.int("ui_show_youKilled") != 0
            || local_vars.int("ui_show_killedBy") != 0
            || cache.broadcast.is_some();
        if !live {
            self.hide();
            return;
        }
        let Some(catalog) = self.catalog.map(|content| &content.menus) else {
            diag::warn_once!(Ui, "MenuCatalog is not loaded; playercard menus cannot run");
            self.hide();
            return;
        };

        let own_team = presentation
            .snapshot()
            .and_then(|s| s.meta.for_client(presentation.client_id()))
            .map(|m| m.client_state_team)
            .unwrap_or(0);
        let host = PlayerCardExprHost {
            menu: None,
            ms: now_ms,
            in_killcam: view.is_some_and(|v| v.in_killcam()),
            game_ended: presentation.snapshot().is_some_and(|s| {
                matches!(
                    s.meta.phase,
                    sim::MatchPhase::Intermission | sim::MatchPhase::PostGame
                )
            }),
            own_team,
            dvars: presentation
                .snapshot()
                .map(|s| s.meta.script_dvars(presentation.client_id()))
                .unwrap_or_else(sim::ScriptDvars::default),
            local_vars,
            cache,
            catalog: Some(catalog),
        };

        let mut list = crate::draw2d::Draw2dList::default();
        let mut any_menu_missing = false;
        let mut table_miss = false;
        let mut empty_paint = false;
        for menu_name in [PLAYERCARD_YOU_KILLED_MENU, PLAYERCARD_KILLED_BY_MENU]
            .into_iter()
            .chain(cache.broadcast.as_ref().map(|_| "playercard_splash"))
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
            if host.table("mp/cardTitleTable.csv").is_none() {
                table_miss = true;
                diag::warn_once!(
                    Ui,
                    "string table `{name}` was not in the UI-zone walk",
                    name = String::from("mp/cardTitleTable.csv")
                );
            }
            if host.table("mp/cardIconTable.csv").is_none() {
                table_miss = true;
                diag::warn_once!(
                    Ui,
                    "string table `{name}` was not in the UI-zone walk",
                    name = String::from("mp/cardIconTable.csv")
                );
            }
            let host = PlayerCardExprHost {
                menu: Some(menu),
                ..host
            };
            let anim = match (menu_name, cache.broadcast.as_ref()) {
                ("playercard_splash", Some((slot, _))) => {
                    let end = slot.start_ms.saturating_add(slot.duration_ms);
                    let (script, start) = if now_ms > end {
                        (&menu.on_close_request, end)
                    } else {
                        (&menu.on_open, slot.start_ms)
                    };
                    let lerp = hud_iw4::item_run_script_lerp(script, start);
                    for command in &lerp.leftover {
                        diag::warn_once!(
                            Ui,
                            "{menu}: menu script `{command}` is not executed",
                            menu = menu_name.to_owned(),
                            command = command.clone()
                        );
                    }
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
                surface,
                ChromeAssets {
                    catalog: Some(catalog),
                    localize: self.strings.map(|state| &state.strings).map(|s| &s.0),
                },
                anim,
                self.exprs,
            );
            for (item, err) in vis_errors {
                diag::warn_once!(
                    Ui,
                    "{menu}[{item}] expression: {err}",
                    menu = menu_name.to_owned()
                );
            }
            if frame_list.cmds.is_empty() {
                empty_paint = true;
            }
            list.cmds.extend(frame_list.cmds);
        }

        let mut fonts: HashMap<String, &asset_game::FontDef> = HashMap::new();

        for cmd in &list.cmds {
            if self
                .hud_images
                .get_native(
                    crate::images::HUD_CHROME_NAMESPACE,
                    &cmd.material,
                    &self.gpu,
                )
                .is_none()
            {
                diag::warn_once!(
                    Ui,
                    "playercard image `{name}` is {miss}",
                    name = cmd.material.clone(),
                    miss = if self.hud_images.has_games_root() {
                        "not a zone atlas and not in the IWD"
                    } else {
                        "no games root is set"
                    }
                );
            }
            if let Draw2dOp::TextRun { font, .. } = &cmd.op {
                if fonts.contains_key(font) {
                    continue;
                }
                if let Some(def) = catalog.font(font) {
                    fonts.insert(font.clone(), def);
                }
            }
        }

        let (quads, _) = tessellate_fonts(&list, &fonts);
        if quads.is_empty() {
            self.hide();
            if !any_menu_missing && !table_miss && empty_paint {
                diag::warn_once!(
                    Ui,
                    "`{name}` paint emitted no tess quads",
                    name = String::from("playercard")
                );
            }
            return;
        }

        self.pass.playercard = TessJob::Quads(quads);
    }
}

pub(crate) fn update_playercard(
    frame: &mut frame::FrameState,
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    let local_vars = hud
        .ui_local_vars
        .as_mut()
        .unwrap_or(&mut hud.frontend_local_vars.0);
    let messages = PlayerCardMessages {
        card_slots: &net.svc_card_slots,
        card_slots_cursor: &mut hud.playercard_slot_cursor,
        splashes: &net.svc_hud_splashes,
        splashes_cursor: &mut hud.playercard_splash_cursor,
        open_menus: &net.svc_open_menus,
        open_menus_cursor: &mut hud.playercard_open_menu_cursor,
        sound: &mut frame.ui_play_sound,
    };
    let mut display = PlayerCardDisplay {
        catalog: assets.frontend,
        strings: assets.session,
        hud_images: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
        pass: &mut hud.pass,
        exprs: &mut hud.expr_cache,
        cg_clock: &net.frame_clock,
    };
    display.update(
        &hud.surface,
        &mut hud.player_card_cache,
        local_vars,
        messages,
        net.local_presentation(),
        Some(&frame.view_subject),
    );
}
