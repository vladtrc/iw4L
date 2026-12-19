use playerstate_iw4::{breath_hold_time_ms, weap_flags};

use crate::draw2d::{Draw2dCmd, Draw2dList, Draw2dOp, Draw2dProvenance, tessellate_single_font};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess, HudImageLoader};

pub(crate) fn update(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    hud.pass.breath_hint = TessJob::Hide;
    let presentation = net.local_presentation();
    if !hud.surface.is_ready()
        || !crate::gameplay_hud_visible(&presentation)
        || frame.hud_input_view.script_menu_open
        || frame.hud_input_view.console_open
        || frame.view_subject.in_killcam()
    {
        return;
    }
    let Some(ps) = presentation.alive_player() else {
        return;
    };
    let weapon = presentation
        .snapshot()
        .and_then(|s| s.turret_weapon(ps.viewlocked_ent_num))
        .unwrap_or_else(|| playerstate_iw4::get_viewmodel_weapon_index(ps));
    let facts = assets.weapons.and_then(|w| {
        w.snapshot_weapon(weapon)
            .ok()
            .and_then(|weapon| weapon.hud_facts())
    });
    if ps.f_weapon_pos_frac != 1.0
        || !facts.is_some_and(|f| f.can_hold_breath || f.scope_zoom.is_variable())
    {
        return;
    }
    let Some(catalog) = assets.frontend.map(|content| &content.menus) else {
        return;
    };
    let Some(item) = catalog
        .get("hud_fullscreen")
        .and_then(|m| m.items.iter().find(|i| i.owner_draw == 113))
    else {
        return;
    };
    let font_name = hud_iw4::ui_get_font_handle(
        item.font_enum,
        hud.surface.scale_virtual_to_real()[1],
        item.text_scale,
    );
    let Some(font) = catalog.font(font_name) else {
        return;
    };
    let input = &frame.hud_input_view;
    let find_bind = |cmds: &[&str]| {
        cmds.iter()
            .find_map(|cmd| input.binding_keys.get(*cmd))
            .map(String::as_str)
            .unwrap_or("UNBOUND")
    };
    let binding = find_bind(&["+holdbreath", "+melee_breath", "+breath_sprint"]);
    let template = assets
        .session
        .and_then(|state| state.strings.0.text("PLATFORM_HOLD_BREATH"));
    let mut text = if ps.weap_flags & weap_flags::HOLD_BREATH != 0 {
        format!(
            "Holding breath  {:.1}s",
            (breath_hold_time_ms(ps) - ps.hold_breath_timer).max(0) as f32 * 0.001
        )
    } else if ps.hold_breath_timer > 0 {
        format!(
            "Recovering breath  {:.1}s",
            ps.hold_breath_timer as f32 * 0.001
        )
    } else {
        template
            .map(|t| hud_iw4::hint_replace_bind(t, binding))
            .unwrap_or_else(|| format!("Hold [{binding}] to steady aim"))
    };
    if let Some(f) = facts.filter(|f| f.scope_zoom.is_variable()) {
        let zoom_bind = find_bind(&["+changezoom", "+melee_zoom"]);
        let hint = format!(
            "[{zoom_bind}] Change zoom  {}/{}",
            ps.scope_zoom_level + 1,
            f.scope_zoom.levels()
        );
        if f.can_hold_breath {
            text.push('\n');
            text.push_str(&hint);
        } else {
            text = hint;
        }
    }
    let nscale = hud_iw4::normalized_text_scale(font.pixel_height, item.text_scale);
    let material = asset_core::AssetRef::bare_name(&font.material).to_owned();
    let list = Draw2dList {
        cmds: text
            .lines()
            .enumerate()
            .map(|(line, text)| {
                let width = crate::chrome::ui_text_width(font, text, item.text_scale);
                let rect = hud.surface.apply_rect(
                    item.rect.x - width * 0.5,
                    item.rect.y + line as f32 * font.pixel_height as f32 * nscale,
                    nscale,
                    nscale,
                    i32::from(item.rect.horz_align),
                    i32::from(item.rect.vert_align),
                );
                Draw2dCmd {
                    material_namespace: HUD_CHROME_NAMESPACE,
                    x: rect.x,
                    y: rect.y,
                    w: rect.w,
                    h: rect.h,
                    s0: 0.0,
                    t0: 0.0,
                    s1: 1.0,
                    t1: 1.0,
                    color: item.fore_color,
                    material: material.clone(),
                    op: Draw2dOp::TextRun {
                        font: font_name.to_owned(),
                        scale: nscale,
                        text: text.to_owned(),
                        loc_key: "PLATFORM_HOLD_BREATH".to_owned(),
                        style: item.text_style,
                        fx: None,
                        glow: None,
                    },
                    provenance: Draw2dProvenance::CgDraw {
                        site: "breath_hint",
                    },
                    layer: 1,
                }
            })
            .collect(),
    };
    let quads = tessellate_single_font(&list, font_name, font);
    let mut hud_images = HudImageLoader {
        cache: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
    };
    if !quads.is_empty() && hud_images.load(HUD_CHROME_NAMESPACE, &material).is_some() {
        hud.pass.breath_hint = TessJob::Quads(quads);
    }
}
