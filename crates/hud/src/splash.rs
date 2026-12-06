use asset_game::{CapturedStringTable, MenuCatalog};
use hud_iw4::{
    ExprError, ExprHost, Operand, SPLASH_COL_DESCRIPTION, SPLASH_COL_DURATION, SPLASH_COL_MATERIAL,
    SPLASH_COL_MENU, SPLASH_COL_TEXT, SPLASH_SLOT_COUNT, SPLASH_TABLE_NAME, SplashSlot,
    activate_splash, item_run_script_lerp, splash_duration_ms, splash_has_icon,
    splash_replace_optional,
};

use crate::chrome::{
    ChromeAssets, ChromeFrame, execute_chrome_menu_with_anim, missing_image_reason,
    tessellate_with_catalog, warn_script_leftover, warn_vis_errors,
};
use crate::expr_host::{HudExprContext, delegate_expr_base, delegate_expr_methods};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess};
use crate::scorebar::milliseconds;

#[derive(Default)]
pub struct PendingSplash {
    pub key: Option<String>,
    pub optional_number: i32,
    queued: std::collections::VecDeque<(String, i32)>,
}

#[derive(Default)]
pub(crate) struct SplashSlots {
    pub slots: [SplashSlot; SPLASH_SLOT_COUNT],
    open: hud_iw4::MenuLerpFromScript,
    close: hud_iw4::MenuLerpFromScript,
}

struct SplashExprHost<'a> {
    ctx: HudExprContext<'a>,
    slots: &'a [SplashSlot; SPLASH_SLOT_COUNT],
    table: Option<&'a CapturedStringTable>,
    input: Option<&'a frame::HudInputView>,
}

impl SplashExprHost<'_> {
    fn live_slot(&self, slot: i32) -> Option<&SplashSlot> {
        let index = if (0..=4).contains(&slot) {
            slot as usize
        } else {
            0
        };
        self.slots.get(index).filter(|s| s.live())
    }

    fn splash_cell(&self, slot: i32, col: i32) -> Option<(&SplashSlot, &str)> {
        let s = self.live_slot(slot)?;
        let cell = self.table.map_or("", |t| t.cell(s.row, col));
        Some((s, cell))
    }

    fn loc(&self, cell: &str) -> String {
        if cell.is_empty() {
            return String::new();
        }
        let key = cell.strip_prefix('@').unwrap_or(cell);
        self.ctx
            .localize
            .and_then(|table| table.text(key))
            .map_or_else(|| key.to_owned(), str::to_owned)
    }

    fn key_for(&self, command: &str) -> String {
        let bound = self.input.and_then(|input| {
            if matches!(command, "+activate" | "+usereload") {
                return input.use_key.clone();
            }
            let slot = command
                .strip_prefix("+actionslot ")?
                .trim()
                .parse::<usize>()
                .ok()?
                .checked_sub(1)?;
            input.action_slot_keys.get(slot)?.clone()
        });
        bound.unwrap_or_else(|| {
            let unbound = self
                .ctx
                .localize
                .and_then(|t| t.text(hud_iw4::KEY_UNBOUND))
                .unwrap_or(hud_iw4::KEY_UNBOUND);
            hud_iw4::unbound_directive(unbound, command)
        })
    }

    fn cell_text(&self, cell: &str, optional_number: i32) -> String {
        let translated = hud_iw4::replace_directive(&self.loc(cell), |cmd| self.key_for(cmd));
        splash_replace_optional(&translated, optional_number)
    }
}

impl ExprHost for SplashExprHost<'_> {
    delegate_expr_base!(ctx);
    delegate_expr_methods!(
        ctx;
        team_field,
        player_field,
        other_team_field,
        gametype_name,
    );

    fn static_dvar_int(&self, index: i32) -> Result<i32, ExprError> {
        let name = self.ctx.static_dvar_name(index)?;
        if name.eq_ignore_ascii_case("splitscreen")
            || name.eq_ignore_ascii_case("camera_thirdPerson")
        {
            Ok(0)
        } else {
            Err(ExprError::Host("static dvar"))
        }
    }

    // The menu's onOpen setLocalVar* expressions only read the live slot, so evaluating
    // them on demand gives the value they would have stored at open.
    fn local_var_string(&self, name: &str) -> Result<Operand, ExprError> {
        let Some(var) = self
            .ctx
            .menu
            .and_then(|m| {
                m.on_open_local_vars
                    .iter()
                    .find(|v| v.name.eq_ignore_ascii_case(name))
            })
        else {
            return Ok(Operand::Str(String::new()));
        };
        hud_iw4::expr::evaluate(&var.expr, self)
    }

    fn splash_text(&self, slot: i32) -> Result<Operand, ExprError> {
        Ok(Operand::Str(
            self.splash_cell(slot, SPLASH_COL_TEXT)
                .map_or_else(String::new, |(s, cell)| {
                    self.cell_text(cell, s.optional_number)
                }),
        ))
    }

    fn splash_description(&self, slot: i32) -> Result<Operand, ExprError> {
        Ok(Operand::Str(
            self.splash_cell(slot, SPLASH_COL_DESCRIPTION)
                .map_or_else(String::new, |(s, cell)| {
                    self.cell_text(cell, s.optional_number)
                }),
        ))
    }

    fn splash_material(&self, slot: i32) -> Result<Operand, ExprError> {
        Ok(Operand::Str(
            self.splash_cell(slot, SPLASH_COL_MATERIAL)
                .map_or_else(String::new, |(_, cell)| cell.to_owned()),
        ))
    }

    fn splash_has_icon(&self, slot: i32) -> Result<Operand, ExprError> {
        Ok(Operand::Int(
            self.splash_cell(slot, SPLASH_COL_MATERIAL)
                .map_or(0, |(_, cell)| i32::from(splash_has_icon(cell))),
        ))
    }

    fn splash_row_num(&self, slot: i32) -> Result<Operand, ExprError> {
        Ok(Operand::Int(self.live_slot(slot).map_or(0, |s| s.row)))
    }

    fn table_lookup(
        &self,
        table: &str,
        col0: i32,
        key: &str,
        result_col: i32,
    ) -> Result<Operand, ExprError> {
        let Some(t) = self.ctx.catalog.and_then(|c| c.string_table(table)) else {
            return Err(ExprError::Host("string table"));
        };
        Ok(Operand::Str(
            t.lookup_row_in_col(col0, key)
                .map(|row| t.cell(row, result_col).to_owned())
                .unwrap_or_default(),
        ))
    }

    fn table_lookup_by_row(&self, table: &str, row: i32, col: i32) -> Result<Operand, ExprError> {
        match self.table {
            Some(t) if table.eq_ignore_ascii_case(SPLASH_TABLE_NAME) => {
                Ok(Operand::Str(String::from(t.cell(row, col))))
            }
            _ => Err(ExprError::Host("splash host table")),
        }
    }
}

fn activate_pending(
    pending: &mut PendingSplash,
    slots: &mut SplashSlots,
    table: Option<&CapturedStringTable>,
    catalog: Option<&MenuCatalog>,
    now_ms: i32,
) -> Option<String> {
    let key = pending.key.take()?;
    let Some(table) = table else {
        pending.key = Some(key);
        return None;
    };
    let Some(row) = table.lookup_row(&key) else {
        return Some(key);
    };
    let duration_ms = splash_duration_ms(table.cell(row, SPLASH_COL_DURATION));
    let (index, slot) = activate_splash(0, row, duration_ms, pending.optional_number, now_ms);
    let menu = catalog.and_then(|c| c.get(table.cell(row, SPLASH_COL_MENU)));
    let end_ms = now_ms.saturating_add(duration_ms);
    slots.open = menu.map_or_else(hud_iw4::MenuLerpFromScript::default, |menu| {
        item_run_script_lerp(&menu.on_open, now_ms)
    });
    slots.close = menu.map_or_else(hud_iw4::MenuLerpFromScript::default, |menu| {
        item_run_script_lerp(&menu.on_close_request, end_ms)
    });
    slots.slots[index] = slot;
    None
}

fn expire_slots(slots: &mut SplashSlots, now_ms: i32) {
    for slot in &mut slots.slots {
        let close_end = slot
            .start_ms
            .saturating_add(slot.duration_ms)
            .saturating_add(slots.close.duration_ms());
        if slot.live() && now_ms > close_end {
            *slot = SplashSlot::default();
        }
    }
}

pub(crate) fn update_splash(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    if !hud.surface.is_ready() {
        return;
    }
    for cmd in net
        .svc_hud_splashes
        .read(&mut hud.splash_cursor)
        .filter(|cmd| cmd.slot == 0)
    {
        hud.pending_splash
            .queued
            .push_back((cmd.key.clone(), cmd.optional));
    }
    let now_ms = if net.frame_clock.started() {
        net.frame_clock.time()
    } else {
        milliseconds() as i32
    };
    expire_slots(&mut hud.splash_slots, now_ms);
    if hud.pending_splash.key.is_none()
        && !hud.splash_slots.slots.iter().any(|s| s.live())
        && let Some((key, optional)) = hud.pending_splash.queued.pop_front()
    {
        hud.pending_splash.key = Some(key);
        hud.pending_splash.optional_number = optional;
    }
    let catalog = assets.frontend.map(|content| &content.menus);
    let table = catalog.and_then(|c| c.string_table(SPLASH_TABLE_NAME));
    if hud.pending_splash.key.is_some() && catalog.is_some() && table.is_none() {
        diag::warn_once!(
            Ui,
            "mp/splashTable.csv was not in the UI-zone StringTable walk"
        );
    }
    hud.pass.splash = TessJob::Hide;
    if let Some(miss) = activate_pending(
        &mut hud.pending_splash,
        &mut hud.splash_slots,
        table,
        catalog,
        now_ms,
    ) {
        diag::warn_once!(Ui, "splashTable has no row `{key}`", key = miss);
        return;
    }
    let Some(live) = hud.splash_slots.slots.iter().find(|s| s.live()).copied() else {
        return;
    };
    let Some(table) = table else {
        diag::warn_once!(
            Ui,
            "mp/splashTable.csv was not in the UI-zone StringTable walk"
        );
        return;
    };
    let menu_name = table.cell(live.row, SPLASH_COL_MENU);
    if menu_name.is_empty() {
        diag::warn_once!(
            Ui,
            "MenuCatalog has no `{name}` for this splash row",
            name = String::new()
        );
        return;
    }
    let Some(menu) = catalog.and_then(|c| c.get(menu_name)) else {
        diag::warn_once!(
            Ui,
            "MenuCatalog has no `{name}` for this splash row",
            name = menu_name.to_owned()
        );
        return;
    };

    let presentation = net.local_presentation();
    let mut promotion;
    let menu = if menu_name.eq_ignore_ascii_case("promotion") {
        promotion = menu.clone();
        let rank = presentation
            .snapshot()
            .and_then(|snap| snap.meta.for_client(presentation.client_id()));
        let icon = rank
            .and_then(|meta| {
                let column = meta.prestige.checked_add(1).filter(|column| *column > 0)?;
                catalog?
                    .string_table("mp/rankIconTable.csv")
                    .map(|table| table.lookup_col(&meta.rank.to_string(), column))
            })
            .unwrap_or("");
        let title = rank
            .and_then(|meta| {
                catalog?
                    .string_table("mp/rankTable.csv")
                    .map(|table| table.lookup_col(&meta.rank.to_string(), 5))
            })
            .unwrap_or("");
        for item in &mut promotion.items {
            if item.name.starts_with("promotion_rank_icon") {
                item.material_exp.clear();
                item.background = icon.to_owned();
            } else if item.name.starts_with("promotion_rank_text") {
                item.text_exp.clear();
                item.text_key = if title.is_empty() {
                    String::new()
                } else {
                    format!("@{}", title.trim_start_matches('@'))
                };
                item.text_literal = false;
            }
        }
        &promotion
    } else {
        menu
    };

    let localize = assets.session.map(|state| &state.strings.0);
    let material = table.cell(live.row, SPLASH_COL_MATERIAL);
    let host = SplashExprHost {
        ctx: HudExprContext {
            ms: now_ms,
            menu: Some(menu),
            catalog,
            localize,
            ..Default::default()
        },
        slots: &hud.splash_slots.slots,
        table: Some(table),
        input: Some(&frame.hud_input_view),
    };
    let lerp = if live.expired(now_ms) {
        &hud.splash_slots.close
    } else {
        &hud.splash_slots.open
    };
    warn_script_leftover(menu_name, &lerp.leftover);
    let ChromeFrame {
        list,
        coverage: _,
        vis_errors,
    } = execute_chrome_menu_with_anim(
        menu,
        &host,
        &hud.surface,
        ChromeAssets { catalog, localize },
        lerp.anim(now_ms),
        &mut hud.expr_cache,
    );
    warn_vis_errors(menu_name, vis_errors);

    let gpu = HudGpuAccess::from_scene(scene);
    for cmd in &list.cmds {
        let _ = hud
            .images
            .get_native(HUD_CHROME_NAMESPACE, &cmd.material, &gpu);
    }
    if !material.is_empty()
        && hud
            .images
            .get_native(HUD_CHROME_NAMESPACE, material, &gpu)
            .is_none()
    {
        diag::warn_once!(
            Ui,
            "splash image `{name}` is {miss}",
            name = material.to_owned(),
            miss = missing_image_reason(&hud.images)
        );
    }

    let quads = tessellate_with_catalog(&list, catalog);
    if quads.is_empty() {
        diag::warn_once!(
            Ui,
            "`{name}` paint emitted no tess quads for a live splash slot",
            name = menu_name.to_owned()
        );
        return;
    }
    hud.pass.splash = TessJob::Quads(quads);
}
