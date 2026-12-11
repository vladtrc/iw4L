use assets::PreparedLocalizedStrings;
use hud_iw4::{
    CG_OWNERDRAW_MANTLE, HINT_MANTLE_MATERIAL, KEY_UNBOUND, PLATFORM_MANTLE,
    default_mp_key_binding, draw_mantle_hint_layout, draw_mantle_hint_visible, hint_replace_bind,
    normalized_text_scale, ui_get_font_handle, ui_text_height, unbound_directive,
};

use crate::chrome::ui_text_width;
use crate::draw2d::{Draw2dCmd, Draw2dList, Draw2dOp, Draw2dProvenance, tessellate_single_font};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess, HudImageLoader};

const HUD_FULLSCREEN: &str = "hud_fullscreen";

fn bind_letter(strings: &PreparedLocalizedStrings) -> Option<String> {
    if let Some(letter) =
        default_mp_key_binding("+gostand").or_else(|| default_mp_key_binding("+moveup"))
    {
        return Some(letter.to_owned());
    }
    Some(unbound_directive(strings.0.text(KEY_UNBOUND)?, "+gostand"))
}

pub(crate) fn update_mantle_hint(
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    hud.pass.mantle_hint = TessJob::Hide;
    let surface = &hud.surface;
    let presentation = net.local_presentation();
    let Some(ps) = presentation.alive_player() else {
        return;
    };
    if !crate::gameplay_hud_visible(&presentation)
        || !draw_mantle_hint_visible(ps.mantle_flags)
        || !surface.is_ready()
    {
        return;
    }
    let Some(catalog) = assets.frontend.map(|content| &content.menus) else {
        diag::warn_once!(Ui, "MenuCatalog is not loaded; Font_s cannot be walked");
        return;
    };
    let Some(item) = catalog.get(HUD_FULLSCREEN).and_then(|m| {
        m.items
            .iter()
            .find(|it| it.owner_draw == CG_OWNERDRAW_MANTLE)
    }) else {
        diag::warn_once!(Ui, "hud_fullscreen has no ownerDraw 80 item");
        return;
    };
    let Some(strings) = assets.session.map(|state| &state.strings) else {
        diag::warn_once!(Ui, "no localized string table is loaded");
        return;
    };
    let Some(template) = strings.0.text(PLATFORM_MANTLE) else {
        diag::warn_once!(
            Ui,
            "key `{key}` has no row in the loaded language",
            key = PLATFORM_MANTLE.to_owned()
        );
        return;
    };
    let Some(bind) = bind_letter(strings) else {
        diag::warn_once!(
            Ui,
            "key `{key}` has no row in the loaded language",
            key = KEY_UNBOUND.to_owned()
        );
        return;
    };
    let text = hint_replace_bind(template, &bind);
    let font_name = ui_get_font_handle(
        item.font_enum,
        surface.scale_virtual_to_real()[1],
        item.text_scale,
    );
    let Some(font) = catalog.font(font_name) else {
        diag::warn_once!(
            Ui,
            "catalog has no Font_s `{name}`",
            name = font_name.to_owned()
        );
        return;
    };

    let nscale = normalized_text_scale(font.pixel_height, item.text_scale);
    let layout = draw_mantle_hint_layout(
        item.rect.x,
        item.rect.y,
        item.rect.w,
        item.rect.h,
        ui_text_width(font, &text, item.text_scale),
        ui_text_height(item.text_scale),
    );
    let horz = i32::from(item.rect.horz_align);
    let vert = i32::from(item.rect.vert_align);
    let text_applied = surface.apply_rect(layout.text_x, layout.text_y, nscale, nscale, horz, vert);
    let pic_applied = surface.apply_rect(
        layout.pic_x,
        layout.pic_y,
        item.rect.w,
        item.rect.h,
        horz,
        vert,
    );

    let mut hud_images = HudImageLoader {
        cache: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
    };
    if hud_images
        .load(HUD_CHROME_NAMESPACE, HINT_MANTLE_MATERIAL)
        .is_none()
    {
        diag::warn_once!(
            Ui,
            "mantle hint image `{name}` is {miss}",
            name = HINT_MANTLE_MATERIAL.to_owned(),
            miss = hud_images.miss_reason()
        );
        return;
    }

    let font_material = asset_core::AssetRef::bare_name(&font.material).to_owned();
    let list = Draw2dList {
        cmds: vec![
            Draw2dCmd {
                material_namespace: HUD_CHROME_NAMESPACE,
                x: (text_applied.x + 0.5).floor(),
                y: (text_applied.y + 0.5).floor(),
                w: text_applied.w,
                h: text_applied.h,
                s0: 0.0,
                t0: 0.0,
                s1: 1.0,
                t1: 1.0,
                color: item.fore_color,
                material: font_material.clone(),
                op: Draw2dOp::TextRun {
                    font: font_name.to_owned(),
                    scale: nscale,
                    text,
                    loc_key: PLATFORM_MANTLE.to_owned(),
                    style: item.text_style,
                    fx: None,
                    glow: None,
                },
                provenance: Draw2dProvenance::CgDraw {
                    site: "mantle_hint",
                },
                layer: 1,
            },
            Draw2dCmd::stretch_pic(
                [
                    (pic_applied.x + 0.5).floor(),
                    (pic_applied.y + 0.5).floor(),
                    pic_applied.w,
                    pic_applied.h,
                ],
                item.fore_color,
                HINT_MANTLE_MATERIAL.to_owned(),
                HUD_CHROME_NAMESPACE,
                Draw2dProvenance::OwnerDraw(CG_OWNERDRAW_MANTLE),
                1,
            ),
        ],
    };
    let quads = tessellate_single_font(&list, font_name, font);
    let tex_ok = hud_images
        .load(HUD_CHROME_NAMESPACE, &font_material)
        .is_some();
    if quads.is_empty() || !tex_ok {
        if !tex_ok && !quads.is_empty() {
            let image = hud_images
                .zone_image_name(&font_material)
                .map(str::to_owned);
            diag::warn_once!(
                Ui,
                "{}",
                match image {
                    Some(image) =>
                        format!("font material `{font_material}` image `{image}` did not upload"),
                    None => format!("font material `{font_material}` has no zone atlas"),
                }
            );
        }
        return;
    }
    hud.pass.mantle_hint = TessJob::Quads(quads);
}
