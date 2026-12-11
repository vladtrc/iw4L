use render_frontend::scene::camera_state::Projection;

use asset_game::MenuDef;
use assets::{BoundWeapons, PreparedWeapons};
use glam::prelude::*;
use hud_iw4::{
    ExprError, ExprHost, LowAmmoWarningQuery, Operand, PERKS_INFO_HD_MENU, SCREEN_BLEND_BLURRED,
    SPECIALTY_NULL, WEAPON_NAME_FADE_DURATION_MS, WEAPON_NAME_FADE_TAIL_MS, WEAPONBAR_HD_MENU,
    draw_player_weapon_low_ammo_warning, fade_color, get_perk_slot_index, is_flashbanged,
    low_ammo_warning_color_pair, low_ammo_warning_pulse_frac, perk_code_key, vec4_lerp,
};
use net::{FrameClock, PresentedSnapshot};
use playerstate_iw4::{ENTITYNUM_NONE, PM_TYPE_DEAD, PlayerState};
use weapon_iw4::{get_viewmodel_weapon_index, player_weapons_find_slot};

use crate::ammo::{
    OWNERDRAW_CLIP, OWNERDRAW_CLIP_LEFT, OWNERDRAW_COMPASS_RING, OWNERDRAW_LOW_AMMO,
    OWNERDRAW_OFFHAND_FRAG, OWNERDRAW_OFFHAND_SMOKE, OWNERDRAW_STOCK, OWNERDRAW_WEAPON_NAME,
    OWNERDRAW_WEAPON_NAME_KILLCAM, WeaponbarAmmo, offhand_ammo, offhand_weapon_index,
    paint_clip_pips, stock_digits, weaponbar_ammo,
};
use crate::chrome::{
    ChromeAssets, ChromeFrame, ChromeGapKind, ChromeMenuAnim, ChromeMenuOverrides,
    ChromeMenuPainter, MenuVisOnError, OwnerDrawArgs, OwnerDrawPaint, missing_image_reason,
    push_owner_pic, push_owner_text, push_owner_text_right_of_rect, tessellate_with_catalog,
};
use crate::draw2d::Draw2dOp;
use crate::expr_host::{
    HudExprContext, delegate_expr_base, delegate_expr_methods, match_game_ended,
};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess};
use crate::scorebar::milliseconds;
use crate::weapon_name::localized_weapon_name;

const EFLAGS_HIDE_AMMO_HUD: u32 = 0x100000;
const WEAPFLAGS_HIDE_AMMO_HUD: u32 = 0x80;
const WEAPON_NAME_RIGHT_INSET: f32 = 28.0;

fn chrome_error(frame: &ChromeFrame) -> Option<String> {
    if let Some((item, error)) = frame.vis_errors.first() {
        return Some(format!("item {item}: {error}"));
    }
    frame
        .coverage
        .gap_ids
        .first()
        .map(|(item, kind)| format!("item {item}: {kind:?}"))
}

fn paint_result(res: Result<(), ChromeGapKind>) -> OwnerDrawPaint {
    match res {
        Ok(()) => OwnerDrawPaint::Painted,
        Err(kind) => OwnerDrawPaint::Gap(kind),
    }
}

struct WeaponbarExprHost<'a> {
    ctx: HudExprContext<'a>,
    weapons: Option<&'a BoundWeapons<'a>>,
    ps: Option<&'a PlayerState>,
    input: Option<&'a frame::HudInputView>,
    fov: f32,
    perk_slots: [u32; 8],
    frag_ammo: i32,
    smoke_ammo: i32,
    stock_ammo: i32,
    clip_ammo: i32,
}

impl ExprHost for WeaponbarExprHost<'_> {
    delegate_expr_base!(ctx);
    delegate_expr_methods!(
        ctx;
        static_dvar_int,
        team_field,
        other_team_field,
        local_var_int,
        gametype_name,
        table_lookup,
        table_lookup_by_row,
    );

    fn binding_label(&self, command: &str) -> Option<&str> {
        let keys = &self.input?.binding_keys;
        keys.get(command)
            .or_else(|| match command {
                "+activate" => keys.get("+usereload"),
                "+usereload" => keys.get("+activate"),
                _ => None,
            })
            .map(String::as_str)
    }

    fn action_slot_usable(&self, slot: i32) -> Result<i32, ExprError> {
        if self
            .ps
            .and_then(|ps| {
                usize::try_from(slot - 1)
                    .ok()
                    .and_then(|i| ps.action_slot_type.get(i))
            })
            .is_some_and(|kind| !matches!(kind, 0..=2))
        {
            return Err(ExprError::Host("nightvision action slot not hosted"));
        }
        Ok(i32::from(
            self.ps
                .and_then(|ps| action_slot_weapon(ps, slot - 1, self.weapons))
                .is_some(),
        ))
    }

    fn key_binding(&self, command: &str) -> Result<Operand, ExprError> {
        let slot = command
            .strip_prefix("+actionslot ")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|i| i.checked_sub(1));
        let text = slot
            .and_then(|i| self.input.and_then(|input| input.action_slot_keys.get(i)))
            .and_then(|key| key.as_deref())
            .unwrap_or("");
        Ok(Operand::Str(text.into()))
    }

    fn player_field(&self, field: &str) -> Result<Operand, ExprError> {
        if field.eq_ignore_ascii_case("fragAmmo") {
            Ok(Operand::Int(self.frag_ammo))
        } else if field.eq_ignore_ascii_case("smokeAmmo") {
            Ok(Operand::Int(self.smoke_ammo))
        } else if field.eq_ignore_ascii_case("stockAmmo") {
            Ok(Operand::Int(self.stock_ammo))
        } else if field.eq_ignore_ascii_case("clipAmmo")
            || field.eq_ignore_ascii_case("clipAmmo_left")
        {
            Ok(Operand::Int(self.clip_ammo))
        } else {
            Err(ExprError::Host("player field"))
        }
    }

    fn local_var_string(&self, name: &str) -> Result<Operand, ExprError> {
        Ok(Operand::Str(self.ctx.local_var_int(name)?.to_string()))
    }

    fn dvar_int(&self, name: &str) -> Result<i32, ExprError> {
        if let Ok(value) = self.ctx.dvar_int(name) {
            return Ok(value);
        }
        if name.eq_ignore_ascii_case("g_hardcore")
            || name.eq_ignore_ascii_case("onlinegame")
            || name.eq_ignore_ascii_case("xblive_privatematch")
            || name.eq_ignore_ascii_case("cg_thirdPersonSpectator")
        {
            Ok(0)
        } else if name.eq_ignore_ascii_case("scr_showperksonspawn") {
            Ok(1)
        } else {
            Err(ExprError::Host("dvarint"))
        }
    }

    fn dvar_float(&self, name: &str) -> Result<f32, ExprError> {
        self.ctx
            .dvars
            .string(name)
            .and_then(|value| value.parse().ok())
            .or_else(|| name.eq_ignore_ascii_case("cg_fov").then_some(self.fov))
            .ok_or(ExprError::Host("dvarfloat"))
    }

    fn get_perk(&self, name: &str) -> Result<Operand, ExprError> {
        let Some(slot) = get_perk_slot_index(name) else {
            return Ok(Operand::Str(SPECIALTY_NULL.to_owned()));
        };
        let code = self.perk_slots.get(slot).copied().unwrap_or(0);
        let Some(key) = perk_code_key(code) else {
            return Ok(Operand::Str(SPECIALTY_NULL.to_owned()));
        };
        let Some(t) = self
            .ctx
            .catalog
            .and_then(|c| c.string_table("mp/perkTable.csv"))
        else {
            return Err(ExprError::Host("perkTable"));
        };
        Ok(Operand::Str(t.lookup_row_in_col(0, &key).map_or_else(
            || SPECIALTY_NULL.to_owned(),
            |row| t.cell(row, 1).to_owned(),
        )))
    }

    fn in_killcam_npc(&self) -> Result<i32, ExprError> {
        Ok(i32::from(
            self.ctx.in_killcam
                && self
                    .ps
                    .is_some_and(|ps| ps.kill_cam_entity != ENTITYNUM_NONE),
        ))
    }

    fn is_reloading(&self) -> Result<i32, ExprError> {
        Ok(i32::from(self.ps.is_some_and(|ps| {
            [ps.weaponstate_primary, ps.weaponstate_secondary]
                .iter()
                .any(|state| (8..=12).contains(state))
        })))
    }

    fn is_item_unlocked(&self, _item: &str) -> Result<i32, ExprError> {
        Ok(0)
    }
}

struct OwnerDrawState<'a> {
    ps: &'a PlayerState,
    weapons: Option<&'a BoundWeapons<'a>>,
    ammo: Option<WeaponbarAmmo>,
    name: Option<String>,
    select_time: i32,
    cg_time: i32,
    yaw: f32,
    north_yaw: f32,
    ticker_stretch: f32,
    hide_ammo: bool,
    hud_visible: bool,
}

fn paint_owner(
    state: &OwnerDrawState<'_>,
    args: OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    if !state.hud_visible
        || (state.hide_ammo && matches!(args.item.owner_draw, OWNERDRAW_CLIP | OWNERDRAW_CLIP_LEFT))
    {
        return OwnerDrawPaint::Painted;
    }
    match args.item.owner_draw {
        145 => paint_heading_tape(state, &args, frame),
        190 if state.ps.e_flags & 0x20000 == 0 => OwnerDrawPaint::Painted,
        171..=174 => paint_action_slot(state, args, frame),
        OWNERDRAW_STOCK => paint_stock(state, &args, frame),
        OWNERDRAW_CLIP | OWNERDRAW_CLIP_LEFT => {
            state.ammo.as_ref().map_or(OwnerDrawPaint::Painted, |ammo| {
                paint_clip_pips(
                    &args,
                    ammo,
                    i32::from(args.item.owner_draw == OWNERDRAW_CLIP_LEFT),
                    frame,
                )
            })
        }
        OWNERDRAW_WEAPON_NAME => paint_weapon_name(state, &args, frame, true),
        OWNERDRAW_WEAPON_NAME_KILLCAM => paint_weapon_name(state, &args, frame, false),
        OWNERDRAW_OFFHAND_FRAG => paint_offhand(state, &args, frame, state.ps.offhand_primary),
        OWNERDRAW_OFFHAND_SMOKE => paint_offhand(state, &args, frame, state.ps.offhand_secondary),
        OWNERDRAW_COMPASS_RING => paint_compass_ring(state, &args, frame),
        OWNERDRAW_LOW_AMMO => paint_low_ammo(state, &args, frame),
        _ => OwnerDrawPaint::Gap(ChromeGapKind::OwnerDraw),
    }
}

fn paint_stock(
    state: &OwnerDrawState<'_>,
    args: &OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    if state.hide_ammo {
        return OwnerDrawPaint::Painted;
    }
    let Some(ammo) = state.ammo.as_ref() else {
        return OwnerDrawPaint::Painted;
    };
    let Some(count) = ammo.stock else {
        return OwnerDrawPaint::Painted;
    };
    if matches!(
        ammo.kind,
        hud_iw4::AmmoCounterClipKind::None | hud_iw4::AmmoCounterClipKind::AltWeapon
    ) {
        return OwnerDrawPaint::Painted;
    }
    paint_result(push_owner_text(
        args,
        &stock_digits(count),
        args.color,
        frame,
    ))
}

fn paint_low_ammo(
    state: &OwnerDrawState<'_>,
    args: &OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    let Some(ammo) = state.ammo.as_ref() else {
        return OwnerDrawPaint::Painted;
    };
    let (Some(clip), Some(stock)) = (ammo.clip, ammo.stock) else {
        return OwnerDrawPaint::Painted;
    };
    let Some(kind) = draw_player_weapon_low_ammo_warning(LowAmmoWarningQuery {
        pm_type: state.ps.pm_type,
        e_flags: state.ps.e_flags,
        weapon: state.ps.weapon,
        ammo_counter_clip: ammo.ammo_counter_clip,
        weaponstate: [state.ps.weaponstate_primary, state.ps.weaponstate_secondary],
        hands: if ammo.dual { 2 } else { 1 },
        clip: [clip, ammo.clip_alt.unwrap_or(0)],
        clip_size: ammo.clip_size,
        stock,
        threshold: ammo.low_ammo_warning_threshold,
        clip_only: ammo.clip_only,
    }) else {
        return OwnerDrawPaint::Painted;
    };
    let Some(text) = args.assets.localize.and_then(|t| t.text(kind.loc_key())) else {
        return OwnerDrawPaint::Gap(ChromeGapKind::Localize);
    };
    let (c1, c2) = low_ammo_warning_color_pair(kind);
    let lerped = vec4_lerp(c1, c2, low_ammo_warning_pulse_frac(state.cg_time));
    let color = lerped.map(|v| v.clamp(0.0, 1.0));
    paint_result(push_owner_text(args, text, color, frame))
}

fn paint_weapon_name(
    state: &OwnerDrawState<'_>,
    args: &OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
    fade: bool,
) -> OwnerDrawPaint {
    if state.hide_ammo {
        return OwnerDrawPaint::Painted;
    }
    let mut color = args.color;
    if fade {
        let Some(alpha) = fade_color(
            state.cg_time,
            state.select_time,
            WEAPON_NAME_FADE_DURATION_MS,
            WEAPON_NAME_FADE_TAIL_MS,
        ) else {
            return OwnerDrawPaint::Painted;
        };
        color[3] *= alpha;
    }
    let Some(name) = state.name.as_deref() else {
        return OwnerDrawPaint::Painted;
    };
    paint_result(push_owner_text_right_of_rect(
        args,
        name,
        WEAPON_NAME_RIGHT_INSET,
        color,
        frame,
    ))
}

fn selected_weapon_index(ps: &PlayerState, selected: u32) -> u32 {
    let owned = i32::try_from(selected)
        .is_ok_and(|weapon| weapon != 0 && player_weapons_find_slot(&ps.weapons, weapon) >= 0);
    if owned { selected } else { ps.weapon }
}

fn paint_offhand(
    state: &OwnerDrawState<'_>,
    args: &OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
    class: i32,
) -> OwnerDrawPaint {
    if state.hide_ammo || args.color[3] <= 0.0 || state.ps.pm_type >= PM_TYPE_DEAD {
        return OwnerDrawPaint::Painted;
    }
    let Some(weapons) = state.weapons else {
        return OwnerDrawPaint::Painted;
    };
    let Some(index) = offhand_weapon_index(state.ps, weapons, class) else {
        return OwnerDrawPaint::Painted;
    };
    let Some(image) = weapons.registry().hud_icon_image_of(index) else {
        return OwnerDrawPaint::Gap(ChromeGapKind::MaterialExp);
    };
    push_owner_pic(
        args,
        image.to_owned(),
        weapons
            .registry()
            .hud_icon_namespace_of(index)
            .expect("owned weapon has a namespace"),
        args.color,
        Draw2dOp::StretchPic,
        frame,
    );
    OwnerDrawPaint::Painted
}

fn paint_heading_tape(
    state: &OwnerDrawState<'_>,
    args: &OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    let Some(material) = background_stem(&args.item.background) else {
        return OwnerDrawPaint::Gap(ChromeGapKind::MaterialExp);
    };
    let before = frame.list.cmds.len();
    push_owner_pic(
        args,
        material,
        HUD_CHROME_NAMESPACE,
        args.color,
        Draw2dOp::StretchPic,
        frame,
    );
    if let Some(cmd) = frame.list.cmds.get_mut(before) {
        let center = -(state.yaw - state.north_yaw) / 360.0;
        cmd.s0 = center - state.ticker_stretch * 0.5;
        cmd.s1 = center + state.ticker_stretch * 0.5;
    }
    OwnerDrawPaint::Painted
}

fn paint_compass_ring(
    state: &OwnerDrawState<'_>,
    args: &OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    let Some(material) = background_stem(&args.item.background) else {
        return OwnerDrawPaint::Gap(ChromeGapKind::MaterialExp);
    };
    push_owner_pic(
        args,
        material,
        HUD_CHROME_NAMESPACE,
        args.color,
        Draw2dOp::RotateSt {
            center_s: 0.5,
            center_t: 0.5,
            radius_st: 0.5,
            scale_final_s: 1.0,
            scale_final_t: 1.0,
            deg: -(state.yaw - state.north_yaw),
        },
        frame,
    );
    OwnerDrawPaint::Painted
}

fn background_stem(background: &str) -> Option<String> {
    let stem = background.trim_start_matches(',').trim();
    (!stem.is_empty()).then(|| stem.to_owned())
}

fn ads_javelin(ps: &PlayerState, weapons: &BoundWeapons<'_>) -> bool {
    let viewmodel = get_viewmodel_weapon_index(ps);
    viewmodel > 0
        && ps.f_weapon_pos_frac == 1.0
        && weapons
            .row(viewmodel)
            .and_then(|weapon| weapon.hud_facts())
            .is_some_and(|facts| facts.guided_overlay())
}

#[derive(Clone, Default)]
pub(crate) struct HudPlayerVis {
    pub ui_active: bool,
    pub flashbanged: bool,
    pub weapon_script: String,
    pub ads_javelin: bool,
    pub missilecam: bool,
    pub emp_jammed: bool,
    pub game_ended: bool,
}

pub(crate) struct HudPlayerVisInput<'w> {
    pub(crate) input: Option<&'w frame::HudInputView>,
    pub(crate) weapons: Option<&'w PreparedWeapons>,
    pub(crate) cg_clock: &'w FrameClock,
}

impl HudPlayerVisInput<'_> {
    pub(crate) fn read(&self, presented: &PresentedSnapshot, local: sim::ClientId) -> HudPlayerVis {
        let ui_active = self.input.is_some_and(|i| i.script_menu_open);
        let Some(ps) = presented.player(local) else {
            return HudPlayerVis {
                ui_active,
                ..HudPlayerVis::default()
            };
        };
        let snapshot = presented.snapshot();
        let bound = self.weapons.map(|weapons| weapons.bound());
        let weapons = bound.as_ref();
        HudPlayerVis {
            ui_active,
            flashbanged: is_flashbanged(
                self.cg_clock.time(),
                ps.shellshock_time,
                ps.shellshock_duration,
                presented
                    .shellshock(local)
                    .map_or(SCREEN_BLEND_BLURRED, |shock| shock.screen_type),
            ) != 0,
            weapon_script: weapons
                .map(|w| {
                    w.registry()
                        .script_name_of(get_viewmodel_weapon_index(ps))
                        .to_owned()
                })
                .unwrap_or_default(),
            ads_javelin: weapons.is_some_and(|w| ads_javelin(ps, w)),
            missilecam: snapshot
                .and_then(|s| s.meta.for_client(local))
                .is_some_and(|m| m.remote_missile.is_some()),
            emp_jammed: ps.other_flags & 0x400 != 0,
            game_ended: match_game_ended(snapshot),
        }
    }
}

fn weapon_lock_view(
    ps: &PlayerState,
    weapons: &BoundWeapons<'_>,
    meta: Option<&sim::ClientSnapshotMeta>,
    time_ms: i32,
    projection: Option<&Projection>,
    surface: &crate::surface::Hud2dSurface,
) -> hud_iw4::WeaponLockView {
    let ads_javelin = ads_javelin(ps, weapons);
    let lock = meta
        .map(|m| m.weapon_lock)
        .filter(|lock| lock.weapon == ps.weapon && ps.health > 0)
        .unwrap_or_default();
    let mut screen_pos = [0.0; 2];
    if lock.flags & 3 != 0
        && let Some(Projection(render_frontend::scene::camera_state::ProjectionState::Perspective(
            projection,
        ))) = projection
    {
        let eye = Vec3::from_array(ps.origin) + Vec3::Z * ps.view_height_current;
        let delta = Vec3::from_array(lock.target) - eye;
        let (forward, right, up) = math_iw4::angle_vectors(ps.viewangles);
        let depth = delta.dot(Vec3::from_array(forward));
        if depth > 0.0 {
            let scale = surface.height() * 0.5 / ((projection.fov * 0.5).tan() * depth);
            screen_pos = [
                surface.width() * 0.5 + delta.dot(Vec3::from_array(right)) * scale,
                surface.height() * 0.5 - delta.dot(Vec3::from_array(up)) * scale,
            ];
        }
    }
    hud_iw4::WeaponLockView {
        ads_javelin,
        time_ms,
        attack_top: lock.flags & 4 != 0,
        attack_direct: lock.flags & 8 != 0,
        locking: lock.locking(),
        locked: lock.locked(),
        too_close: lock.too_close(),
        screen_pos,
    }
}

fn ammo_hud_hidden(ps: &PlayerState) -> bool {
    (ps.e_flags & EFLAGS_HIDE_AMMO_HUD) != 0 || (ps.weap_flags & WEAPFLAGS_HIDE_AMMO_HUD) != 0
}

fn paint_weaponbar_menu<'a>(
    menu: &'a MenuDef,
    host: &mut WeaponbarExprHost<'a>,
    owner_state: &OwnerDrawState<'_>,
    surface: &crate::surface::Hud2dSurface,
    chrome_assets: ChromeAssets<'_>,
    exprs: &mut crate::expr_cache::MenuExprCache,
    label: &str,
) -> ChromeFrame {
    host.ctx.menu = Some(menu);
    let mut hook =
        |args: OwnerDrawArgs<'_>, frame: &mut ChromeFrame| paint_owner(owner_state, args, frame);
    let frame = ChromeMenuPainter::new(
        menu,
        host,
        surface,
        chrome_assets,
        ChromeMenuAnim::IDENTITY,
        exprs,
    )
    .paint(
        MenuVisOnError::HideAll,
        Some(&mut hook),
        ChromeMenuOverrides::default(),
    );
    if let Some(error) = chrome_error(&frame) {
        diag::warn_once!(Ui, "{label}: {error}", label = label.to_owned());
    }
    frame
}

pub(crate) fn update_weaponbar(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    if !hud.surface.is_ready() {
        return;
    }
    hud.pass.weaponbar = TessJob::Hide;
    let presentation = net.local_presentation();
    let Some(ps) = presentation.player() else {
        return;
    };
    let local_vars = hud
        .ui_local_vars
        .as_ref()
        .unwrap_or(&hud.frontend_local_vars.0);
    let Some(catalog) = assets.frontend.map(|content| &content.menus) else {
        if local_vars.int("ui_show_perks") != 0 {
            diag::warn_once!(Ui, "MenuCatalog is not loaded; perks_info_hd cannot run");
        }
        diag::warn_once!(
            Ui,
            "MenuCatalog has no `{name}`",
            name = WEAPONBAR_HD_MENU.to_owned()
        );
        return;
    };

    let weapons = assets.weapons.map(|w| w.bound());
    let snapshot = presentation.snapshot();
    let client = presentation.client_id();
    let meta = snapshot.and_then(|s| s.meta.for_client(client));
    let ammo = weapons.as_ref().and_then(|w| weaponbar_ammo(ps, w, meta));
    let viewmodel = get_viewmodel_weapon_index(ps);
    let weapon_script = weapons
        .as_ref()
        .map(|w| w.registry().script_name_of(viewmodel))
        .unwrap_or_default();
    let name = localized_weapon_name(
        selected_weapon_index(ps, net.weapon_select.index),
        weapons.as_ref(),
        assets.session.map(|state| &state.strings),
    );
    let dvars = snapshot
        .map(|s| s.meta.script_dvars(client))
        .unwrap_or_default();
    let hide_ammo = ammo_hud_hidden(ps) || dvars.int("ammocounterhide").is_some_and(|v| v != 0);
    let cg_time = net.frame_clock.time();
    let shock_screen_type = presentation
        .shellshock()
        .map_or(SCREEN_BLEND_BLURRED, |shock| shock.screen_type);
    let mut host = WeaponbarExprHost {
        ctx: HudExprContext {
            ms: milliseconds() as i32,
            catalog: Some(catalog),
            dvars,
            local_vars: Some(local_vars),
            weapon_lock: Some(weapons.as_ref().map_or_else(
                hud_iw4::WeaponLockView::default,
                |w| {
                    weapon_lock_view(
                        ps,
                        w,
                        meta,
                        cg_time,
                        scene.active_camera.projection(),
                        &hud.surface,
                    )
                },
            )),
            weapon_script: Some(&weapon_script),
            game_ended: Some(match_game_ended(snapshot)),
            in_killcam: frame.view_subject.in_killcam(),
            ui_active: frame.hud_input_view.script_menu_open,
            missilecam: meta.is_some_and(|m| m.remote_missile.is_some()),
            emp_jammed: ps.other_flags & 0x400 != 0,
            flashbanged: Some(is_flashbanged(
                cg_time,
                ps.shellshock_time,
                ps.shellshock_duration,
                shock_screen_type,
            )),
            ..Default::default()
        },
        weapons: weapons.as_ref(),
        ps: Some(ps),
        input: Some(&frame.hud_input_view),
        fov: frame.settings.fov,
        perk_slots: ps.perk_slots,
        frag_ammo: weapons
            .as_ref()
            .map_or(0, |w| offhand_ammo(ps, w, ps.offhand_primary)),
        smoke_ammo: weapons
            .as_ref()
            .map_or(0, |w| offhand_ammo(ps, w, ps.offhand_secondary)),
        stock_ammo: ammo.as_ref().and_then(|a| a.stock).unwrap_or(0),
        clip_ammo: ammo.as_ref().and_then(|a| a.clip).unwrap_or(0),
    };
    let owner_state = OwnerDrawState {
        ps,
        weapons: weapons.as_ref(),
        ammo,
        name,
        select_time: net.weapon_select.time,
        cg_time,
        yaw: ps.viewangles[1],
        north_yaw: assets
            .compass
            .and_then(|c| c.at(ps.origin))
            .and_then(|c| c.north_yaw)
            .unwrap_or(0.0),
        ticker_stretch: dvars
            .string("compassTickertapeStretch")
            .and_then(|v| v.parse::<f32>().ok())
            .unwrap_or(0.5)
            .clamp(0.01, 1.0),
        hide_ammo,
        hud_visible: crate::gameplay_hud_visible(&presentation),
    };
    let chrome_assets = ChromeAssets {
        catalog: Some(catalog),
        localize: assets.session.map(|state| &state.strings.0),
    };
    let mut list = crate::draw2d::Draw2dList::default();

    if let Some(menu) = catalog.get(WEAPONBAR_HD_MENU) {
        let f = paint_weaponbar_menu(
            menu,
            &mut host,
            &owner_state,
            &hud.surface,
            chrome_assets,
            &mut hud.expr_cache,
            "weaponbar_hd",
        );
        list.cmds.extend(f.list.cmds);
    } else {
        diag::warn_once!(
            Ui,
            "MenuCatalog has no `{name}`",
            name = WEAPONBAR_HD_MENU.to_owned()
        );
    }

    for menu_name in [
        "dpad_hd",
        "javelin_overlay_hd",
        "missilecam_hud_hd",
        "remote_chopper_overlay_hd",
        "ac130_hud_hd",
    ] {
        if menu_name == "dpad_hd" && host.ctx.in_killcam {
            continue;
        }
        if let Some(menu) = catalog.get(menu_name) {
            let f = paint_weaponbar_menu(
                menu,
                &mut host,
                &owner_state,
                &hud.surface,
                chrome_assets,
                &mut hud.expr_cache,
                "weaponbar_hd",
            );
            list.cmds.extend(f.list.cmds);
        }
    }

    let perks_live =
        host.ctx.ms.wrapping_sub(local_vars.int("ui_show_perks")) < 5000 || host.ctx.in_killcam;
    if let Some(menu) = catalog.get(PERKS_INFO_HD_MENU) {
        if catalog.string_table("mp/perkTable.csv").is_none() && perks_live {
            diag::warn_once!(
                Ui,
                "string table `{name}` was not in the UI-zone walk",
                name = String::from("mp/perkTable.csv")
            );
        }
        let f = paint_weaponbar_menu(
            menu,
            &mut host,
            &owner_state,
            &hud.surface,
            chrome_assets,
            &mut hud.expr_cache,
            "perks_info_hd",
        );
        if perks_live && f.list.cmds.is_empty() && f.coverage.vis_false < f.coverage.items_total {
            diag::warn_once!(
                Ui,
                "`{name}` paint emitted no tess quads",
                name = PERKS_INFO_HD_MENU.to_owned()
            );
        }
        list.cmds.extend(f.list.cmds);
    } else if perks_live {
        diag::warn_once!(
            Ui,
            "MenuCatalog has no `{name}`",
            name = PERKS_INFO_HD_MENU.to_owned()
        );
    }

    let gpu = HudGpuAccess::from_scene(scene);
    for cmd in &list.cmds {
        if hud
            .images
            .get_native(cmd.material_namespace, &cmd.material, &gpu)
            .is_none()
        {
            let miss = missing_image_reason(&hud.images);
            if matches!(
                cmd.provenance,
                crate::draw2d::Draw2dProvenance::OwnerDraw(OWNERDRAW_COMPASS_RING)
            ) || cmd.material.contains("compass_letters")
            {
                diag::warn_once!(
                    Ui,
                    "compass ring image `{name}` is {miss}",
                    name = cmd.material.clone()
                );
            } else if matches!(&cmd.provenance, crate::Draw2dProvenance::MenuItem { menu, .. } if menu == PERKS_INFO_HD_MENU)
            {
                diag::warn_once!(
                    Ui,
                    "perk image `{name}` is {miss}",
                    name = cmd.material.clone()
                );
            } else {
                diag::warn_once!(
                    Ui,
                    "weaponbar_hd: {error}",
                    error = format!("image `{}` is {miss}", cmd.material)
                );
            }
        }
    }

    let quads = tessellate_with_catalog(&list, Some(catalog));
    if !quads.is_empty() {
        hud.pass.weaponbar = TessJob::Quads(quads);
    }
}

fn action_slot_weapon(
    ps: &PlayerState,
    slot: i32,
    weapons: Option<&BoundWeapons<'_>>,
) -> Option<u32> {
    let slot = usize::try_from(slot).ok()?;
    if ps.weap_flags & 2 != 0 {
        return None;
    }
    if ps.action_slot_type.get(slot) == Some(&2) {
        let weapons = weapons?;
        let weapon = if weapons.row(ps.weapon)?.hud_facts()?.is_alternate() {
            ps.weapon_primary
        } else {
            weapons.registry().alternate_of(ps.weapon)
        };
        return (weapon != 0).then_some(weapon);
    }
    if ps.action_slot_type.get(slot) != Some(&1) {
        return None;
    }
    let weapon = *ps.action_slot_param.get(slot)?;
    (weapon != 0 && ps.weapons.contains(&weapon)).then_some(weapon as u32)
}

fn action_slot_atlas_uv(atlas: [u8; 2], time_ms: i32) -> [f32; 4] {
    let rows = usize::from(atlas[0].max(1));
    let cols = usize::from(atlas[1].max(1));
    let frame = (time_ms.max(0) as usize / 50) % (rows * cols);
    let s0 = (frame % cols) as f32 / cols as f32;
    let t0 = (frame / cols) as f32 / rows as f32;
    [s0, t0, s0 + 1.0 / cols as f32, t0 + 1.0 / rows as f32]
}

fn paint_action_slot(
    state: &OwnerDrawState<'_>,
    mut args: OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    let slot = args.item.owner_draw - 171;
    if state
        .ps
        .action_slot_type
        .get(slot as usize)
        .is_some_and(|kind| !matches!(kind, 0..=2))
    {
        return OwnerDrawPaint::Gap(ChromeGapKind::OwnerDraw);
    }
    let Some(weapon) = action_slot_weapon(state.ps, slot, state.weapons) else {
        return OwnerDrawPaint::Painted;
    };
    let Some((material, ratio)) = state
        .weapons
        .and_then(|w| w.registry().dpad_icon_of(weapon))
    else {
        return OwnerDrawPaint::Gap(ChromeGapKind::MaterialExp);
    };
    let weapons = state.weapons.expect("dpad_icon_of succeeded");
    match ratio {
        1 => args.rect.w *= 2.0,
        2 => {
            args.rect.w *= 2.0;
            args.rect.y += args.rect.h * 0.25;
            args.rect.h *= 0.5;
        }
        _ => {}
    }
    let cmd_index = frame.list.cmds.len();
    push_owner_pic(
        &args,
        material.to_owned(),
        weapons
            .registry()
            .component_namespace_of(weapon, asset_game::WeaponComponent::Material)
            .expect("owned weapon namespace"),
        args.color,
        Draw2dOp::StretchPic,
        frame,
    );
    if let Some(atlas) = weapons.registry().dpad_icon_atlas_of(weapon) {
        let [s0, t0, s1, t1] = action_slot_atlas_uv(atlas, state.cg_time);
        if let Some(cmd) = frame.list.cmds.get_mut(cmd_index) {
            cmd.s0 = s0;
            cmd.t0 = t0;
            cmd.s1 = s1;
            cmd.t1 = t1;
        }
    }
    OwnerDrawPaint::Painted
}
