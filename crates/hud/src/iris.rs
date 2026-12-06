use hud_iw4::{WeaponAdsOverlayFacts, draw_ads_overlay_layout, draw_weap_reticle};
use net::ViewweaponAim;
use weapon_iw4::get_viewmodel_weapon_index;

use crate::gpu_list::{PackedList, sprite_uv};
use crate::images::{HudGpuAccess, HudImages, HudSampling};
use crate::presentation_scale::{PresentationScale, ScaleClass};
use gpu_core::texture::TextureHandle;

#[derive(Default)]
pub(crate) struct IrisLetterboxFill {
    source: Option<TextureHandle>,
    handle: Option<TextureHandle>,
}

#[derive(Default)]
pub(crate) struct IrisSprites(pub PackedList);

pub(crate) fn overlay_frame_texel(width: u32, height: u32, rgba: &[u8]) -> Option<[u8; 4]> {
    if width == 0 || height == 0 {
        return None;
    }
    let y = height / 2;
    let mut opaque = None;
    for x in 0..width {
        let i = ((y * width + x) * 4) as usize;
        if i + 3 >= rgba.len() {
            return opaque;
        }
        let p = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
        if p[3] < 250 {
            continue;
        }
        if opaque.is_none() {
            opaque = Some(p);
        }
        if p[0] <= 16 && p[1] <= 16 && p[2] <= 16 {
            return Some(p);
        }
    }
    opaque
}

pub(crate) struct IrisOverlay<'w> {
    hud_images: &'w mut HudImages,
    gpu: HudGpuAccess<'w>,
    fill: &'w mut IrisLetterboxFill,
    sprites: &'w mut IrisSprites,
}

impl IrisOverlay<'_> {
    fn hide(&mut self) {
        self.sprites.0 = PackedList::default();
    }

    fn render(
        &mut self,
        surface: &crate::surface::Hud2dSurface,
        aim: &ViewweaponAim,
        facts: &asset_game::WeaponHudFacts,
        alpha: Option<f32>,
        namespace: asset_core::FamilyId,
        image_name: &str,
    ) {
        let Some(handle) = self.hud_images.get_sampled_native(
            namespace,
            image_name,
            HudSampling::Data,
            None,
            &self.gpu,
        ) else {
            diag::warn_once!(
                Ui,
                "iris image `{name}` is {miss}",
                name = image_name.to_owned(),
                miss = self.hud_images.miss_reason()
            );
            self.hide();
            return;
        };

        let scale = PresentationScale::from_window(surface.width(), surface.height());
        let factor = scale.factor(ScaleClass::ProjectionBound);
        let cx = scale.width() * 0.5;
        let cy = scale.height() * 0.5;
        let xhair = if aim.live {
            (aim.xhair_x * factor, aim.xhair_y * factor)
        } else {
            (0.0, 0.0)
        };
        let Some(alpha) = alpha else {
            self.hide();
            return;
        };
        let layout = draw_ads_overlay_layout(facts.ads_overlay_width, facts.ads_overlay_height);

        let inner_left = (cx + xhair.0 + layout.inner_x * factor).round();
        let inner_top = (cy + xhair.1 + layout.inner_y * factor).round();
        let inner_right = (cx + xhair.0 + (layout.inner_x + layout.inner_w) * factor).round();
        let inner_bottom = (cy + xhair.1 + (layout.inner_y + layout.inner_h) * factor).round();
        self.sprites.0 = PackedList::default();
        self.hud_images.ensure_rgba(namespace, image_name);
        let fill = fill_for_overlay(
            &mut self.fill,
            &handle,
            self.hud_images.rgba(namespace, image_name),
            &self.gpu,
        );
        let quad = layout.quads[0];
        if let Some(fill) = fill {
            let frame_x = (quad.w * factor * 1.5 / handle.texture.width() as f32).ceil();
            let frame_y = (quad.h * factor * 1.5 / handle.texture.height() as f32).ceil();
            let fill_left = (inner_left + frame_x).clamp(0.0, scale.width());
            let fill_right = (inner_right - frame_x).clamp(fill_left, scale.width());
            let fill_top = (inner_top + frame_y).clamp(0.0, scale.height());
            let fill_bottom = (inner_bottom - frame_y).clamp(fill_top, scale.height());
            let fill_width = fill_right - fill_left;
            let screen_w = scale.width().round();
            let screen_h = scale.height().round();
            for strip in 0..4 {
                let placed = match strip {
                    0 if fill_left > 0.0 => Some((0.0, 0.0, fill_left, screen_h)),
                    1 if screen_w > fill_right => {
                        Some((fill_right, 0.0, screen_w - fill_right, screen_h))
                    }
                    2 if fill_top > 0.0 => Some((fill_left, 0.0, fill_width, fill_top)),
                    3 if screen_h > fill_bottom => {
                        Some((fill_left, fill_bottom, fill_width, screen_h - fill_bottom))
                    }
                    _ => None,
                };
                let Some((left, top, width, height)) = placed else {
                    continue;
                };
                // The previous node had a background and a textured foreground.
                self.sprites.0.push_sprite(
                    fill.handle.clone(),
                    [left, top, width, height],
                    sprite_uv(0, false, false),
                    [1.0, 1.0, 1.0, alpha],
                );
                self.sprites.0.push_sprite(
                    fill.handle.clone(),
                    [left, top, width, height],
                    sprite_uv(0, false, false),
                    [1.0, 1.0, 1.0, alpha],
                );
            }
        }
        for quad in layout.live_quads() {
            let left = (cx + xhair.0 + quad.x * factor).round();
            let top = (cy + xhair.1 + quad.y * factor).round();
            let right = (cx + xhair.0 + (quad.x + quad.w) * factor).round();
            let bottom = (cy + xhair.1 + (quad.y + quad.h) * factor).round();
            self.sprites.0.push_sprite(
                handle.clone(),
                [left, top, right - left, bottom - top],
                sprite_uv(0, quad.flip_s, quad.flip_t),
                [1.0, 1.0, 1.0, alpha],
            );
        }
    }
}

pub(crate) fn update_iris(
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    let presentation = net.local_presentation();
    let ads_position_to_ads = hud.reticle_ads_latch.position_to_ads;
    let mut iris = IrisOverlay {
        hud_images: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
        fill: &mut hud.iris_letterbox_fill,
        sprites: &mut hud.iris_sprites,
    };
    if !crate::gameplay_hud_visible(&presentation) {
        iris.hide();
        return;
    }
    let Some(ps) = presentation.player() else {
        iris.hide();
        return;
    };

    let held = presentation
        .snapshot()
        .and_then(|s| s.turret_weapon(ps.viewlocked_ent_num))
        .unwrap_or_else(|| get_viewmodel_weapon_index(ps));
    let viewmodel_index = presentation
        .snapshot()
        .and_then(|s| {
            s.weapon_visuals(presentation.client_id())
                .find(|&(source, _)| source == held)
        })
        .map_or_else(|| assets::viewmodel_scope_donor(held), |(_, donor)| donor);
    let Some(weapons) = assets.weapons else {
        iris.hide();
        return;
    };
    let Some(facts) = weapons
        .snapshot_weapon(viewmodel_index)
        .ok()
        .and_then(|weapon| weapon.hud_facts())
    else {
        iris.hide();
        return;
    };

    let hud_iris = weapons.registry().overlay_is_hud_iris(viewmodel_index);
    let weap = WeaponAdsOverlayFacts {
        ads_zoom_in_frac: facts.ads_zoom_in_frac,
        ads_zoom_out_frac: facts.ads_zoom_out_frac,
        overlay_material: u32::from(hud_iris),
        overlay_reticle: if hud_iris {
            if facts.overlay_reticle != 0 {
                facts.overlay_reticle
            } else {
                1
            }
        } else {
            0
        },
        ads_overlay_width: facts.ads_overlay_width,
        ads_overlay_height: facts.ads_overlay_height,
        ..WeaponAdsOverlayFacts::default()
    };
    if !hud.surface.is_ready() {
        iris.hide();
        return;
    }
    let frame = draw_weap_reticle(
        ps.f_weapon_pos_frac,
        ads_position_to_ads,
        hud.surface.height(),
        ps.other_flags,
        &weap,
    );
    let gate = frame.overlay_alpha.is_some();

    if !gate {
        iris.hide();
        return;
    }
    if weap.overlay_material == 0 {
        iris.hide();
        return;
    }
    if facts.ads_overlay_width <= 0.0 || facts.ads_overlay_height <= 0.0 {
        diag::warn_once!(Ui, "adsOverlayWidth×Height is not a drawable rect");
        iris.hide();
        return;
    }
    let Some(image_name) = weapons.registry().overlay_image_of(viewmodel_index) else {
        diag::warn_once!(Ui, "{}", {
            let material: Option<String> = weapons
                .registry()
                .overlay_material_of(viewmodel_index)
                .map(str::to_owned);
            match material {
                Some(name) => format!("overlay material `{name}` names no image"),
                None => "overlayMaterial is authored and names no material".to_owned(),
            }
        });
        iris.hide();
        return;
    };

    let weapon_ns = weapons
        .registry()
        .component_namespace_of(viewmodel_index, asset_game::WeaponComponent::OverlayImage)
        .unwrap_or(crate::images::HUD_CHROME_NAMESPACE);
    iris.render(
        &hud.surface,
        &net.viewweapon_aim,
        &facts,
        frame.overlay_alpha,
        weapon_ns,
        image_name,
    );
}

struct SampledFill {
    handle: TextureHandle,
}

fn fill_for_overlay(
    fill: &mut IrisLetterboxFill,
    overlay: &TextureHandle,
    data: Option<&(u32, u32, Vec<u8>)>,
    gpu: &HudGpuAccess,
) -> Option<SampledFill> {
    if fill.source.as_ref() == Some(overlay) {
        return fill.handle.clone().map(|handle| SampledFill { handle });
    }
    fill.source = Some(overlay.clone());
    fill.handle = None;
    let (width, height, data) = data?;
    let rgba = overlay_frame_texel(*width, *height, data)?;
    let handle = gpu.upload(1, 1, rgba.to_vec(), HudSampling::Data, None)?;
    fill.handle = Some(handle.clone());
    Some(SampledFill { handle })
}
