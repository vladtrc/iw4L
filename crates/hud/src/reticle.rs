use frame::ViewSubject;
use hud_iw4::{
    CG_CROSSHAIR_ALPHA_DEFAULT, CG_CROSSHAIR_ALPHA_MIN_DEFAULT, HipCrosshairGate,
    SCREEN_BLEND_BLURRED, WeaponAdsCrosshairFacts, WeaponReticleFacts, calc_reticle_alpha,
    calc_reticle_spread, hip_crosshair_trans_scale, hip_crosshair_visible, is_flashbanged,
    reticle_draw_size,
};
use movement_iw4::mantle::is_weapon_inactive;
use net::ViewweaponAim;
use playerstate_iw4::{KillCamMode, ThirdPersonViewInputs, is_third_person_view};
use render_frontend::scene::camera_state::Projection;
use weapon_iw4::{
    SpreadOverrideState, WeaponSpreadFacts, get_spread_for_weapon, get_viewmodel_weapon_index,
    perk_weap_spread_multiplier, should_apply_view_org_bob,
};

use crate::gpu_list::{PackedList, sprite_uv};
use crate::images::HudImages;
use crate::images::{HudGpuAccess, HudSampling};
use crate::presentation_scale::{PresentationScale, ScaleClass};
use render_gpu::resources::texture::TextureHandle;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ReticleQuad {
    Side(u8),

    Center,
}

#[derive(Default)]
pub(crate) struct ReticleAdsLatch {
    last_frac: f32,
    pub(crate) position_to_ads: bool,
}

#[derive(Default)]
pub(crate) struct ReticleSprites(pub PackedList);

pub(crate) struct ReticleRenderer<'w> {
    hud_images: &'w mut HudImages,
    gpu: HudGpuAccess<'w>,
    ads_latch: &'w mut ReticleAdsLatch,
    sprites: &'w mut ReticleSprites,
    cameras: &'w render_frontend::scene::ActiveSceneCamera,
    started: &'w frame::EventJournal<frame::LifeStarted>,
    started_cursor: &'w mut frame::JournalCursor,
    view: &'w ViewSubject,
}

impl ReticleRenderer<'_> {
    fn begin_frame(&mut self, client: u32) {
        for ev in self.started.read(self.started_cursor) {
            if ev.client == client {
                *self.ads_latch = ReticleAdsLatch::default();
            }
        }
    }

    fn track_ads(&mut self, frac: f32) {
        if frac > self.ads_latch.last_frac + 1e-4 {
            self.ads_latch.position_to_ads = true;
        } else if frac + 1e-4 < self.ads_latch.last_frac {
            self.ads_latch.position_to_ads = false;
        }
        self.ads_latch.last_frac = frac;
    }

    fn rendering_third_person(
        &self,
        presentation: &net::LocalPresentation,
        settings: &frame::GameSettings,
        ps: &playerstate_iw4::PlayerState,
    ) -> bool {
        let linked_weapon_view = presentation
            .snapshot()
            .and_then(|snapshot| snapshot.meta.for_client(presentation.client_id()))
            .is_some_and(|meta| meta.linked_weapon_view.is_some());
        (self.view.in_killcam() && ps.kill_cam_entity != playerstate_iw4::ENTITYNUM_NONE)
            || (!linked_weapon_view
                && is_third_person_view(ThirdPersonViewInputs {
                    pm_type: ps.pm_type,
                    other_flags: ps.other_flags,
                    link_flags: ps.link_flags,
                    cg_third_person: settings.third_person && !self.view.in_killcam(),
                    in_killcam: self.view.in_killcam(),
                    killcam_mode: KillCamMode::Mode0,
                }))
    }

    fn hide(&mut self) {
        self.sprites.0 = PackedList::default();
    }

    fn render(
        &mut self,
        surface: &crate::surface::Hud2dSurface,
        aim: &ViewweaponAim,
        ps: &playerstate_iw4::PlayerState,
        facts: &asset_game::WeaponHudFacts,
        weapons: &asset_game::WeaponRegistry,
        viewmodel_index: u32,
    ) {
        let Some(assets) = weapons.reticle_of(viewmodel_index) else {
            diag::warn_once!(
                Ui,
                "weapon index {viewmodel_index} authored no reticle material in either slot"
            );
            self.hide();
            return;
        };

        let Some(tan_half) = self.cameras.projection().and_then(|p| match p {
            Projection(render_frontend::scene::camera_state::ProjectionState::Perspective(persp)) => {
                Some((persp.fov * 0.5).tan())
            }
            _ => None,
        }) else {
            self.hide();
            return;
        };
        let reticle_facts = WeaponReticleFacts {
            i_reticle_min_ofs: facts.i_reticle_min_ofs,
            hip_reticle_side_pos: facts.hip_reticle_side_pos,
            i_reticle_side_size: facts.i_reticle_side_size,
        };
        let ads_xf = WeaponAdsCrosshairFacts {
            ads_aim_pitch: facts.ads_aim_pitch,
            ads_crosshair_in_frac: facts.ads_crosshair_in_frac,
            ads_crosshair_out_frac: facts.ads_crosshair_out_frac,
        };
        let spread_facts = WeaponSpreadFacts {
            stand_min: facts.hip_spread_stand_min,
            ducked_min: facts.hip_spread_ducked_min,
            prone_min: facts.hip_spread_prone_min,
            stand_max: facts.hip_spread_stand_max,
            ducked_max: facts.hip_spread_ducked_max,
            prone_max: facts.hip_spread_prone_max,
        };
        let aim_spread = ps.aim_spread_scale;

        let trans_scale = hip_crosshair_trans_scale(
            ps.f_weapon_pos_frac,
            self.ads_latch.position_to_ads,
            &ads_xf,
            tan_half,
        );
        let side_size_v = reticle_draw_size(&reticle_facts, trans_scale);
        let cone = get_spread_for_weapon(
            ps.view_height_current,
            ps.spread_override,
            SpreadOverrideState::from_i32(ps.spread_override_state),
            &spread_facts,
            perk_weap_spread_multiplier(ps.perks[0]),
        );
        let gap_v = calc_reticle_spread(
            cone.min,
            cone.max,
            aim_spread,
            trans_scale,
            tan_half,
            &reticle_facts,
            side_size_v,
        );

        let cook_size = if facts.cooks_grenade && ps.grenade_time_left > 0 {
            (ps.grenade_time_left % 1000) as f32 / 100.0
        } else {
            0.0
        };
        let center_size_v = (assets.center_size as f32 + cook_size) * trans_scale;
        let alpha = calc_reticle_alpha(
            1.0,
            CG_CROSSHAIR_ALPHA_DEFAULT,
            CG_CROSSHAIR_ALPHA_MIN_DEFAULT,
            aim_spread,
        );

        let scale = PresentationScale::from_window(surface.width(), surface.height());
        let factor = scale.factor(ScaleClass::ProjectionBound);
        let cx = scale.width() * 0.5;
        let cy = scale.height() * 0.5;

        let xhair_px = if aim.live {
            (aim.xhair_x * factor, aim.xhair_y * factor)
        } else {
            (0.0, 0.0)
        };

        let weapon_ns = weapons
            .component_namespace_of(viewmodel_index, asset_game::WeaponComponent::Material)
            .unwrap_or(crate::images::HUD_CHROME_NAMESPACE);
        let center = resolve_slot(
            "centre",
            assets.center_authored,
            &assets.center_image,
            weapon_ns,
            &mut self.hud_images,
            &self.gpu,
        );
        let side = resolve_slot(
            "side",
            assets.side_authored,
            &assets.side_image,
            weapon_ns,
            &mut self.hud_images,
            &self.gpu,
        );
        let center_handle = center.handle();
        let side_handle = side.handle();
        if let Some(cause) = material_gap_cause(&center, &side) {
            diag::warn_once!(Ui, "{}", cause)
        }

        self.sprites.0 = PackedList::default();
        for quad in [
            ReticleQuad::Side(0),
            ReticleQuad::Side(1),
            ReticleQuad::Side(2),
            ReticleQuad::Side(3),
            ReticleQuad::Center,
        ] {
            let (handle, size_v, offset) = match quad {
                ReticleQuad::Center => (center_handle.clone(), center_size_v, None),
                ReticleQuad::Side(i) => (side_handle.clone(), side_size_v[0], Some(i)),
            };
            let Some(handle) = handle else {
                continue;
            };
            if size_v <= 0.0 {
                continue;
            }
            let size = size_v * factor;
            let (dx, dy, turns) = match offset {
                None => (0.0, 0.0, 0u8),
                Some(0) => (0.0, -(gap_v[1] * factor), 0),
                Some(1) => (gap_v[0] * factor, 0.0, 1),
                Some(2) => (0.0, gap_v[1] * factor, 2),
                Some(_) => (-(gap_v[0] * factor), 0.0, 3),
            };
            self.sprites.0.push_sprite(
                handle,
                [
                    cx + xhair_px.0 + dx - size * 0.5,
                    cy + xhair_px.1 + dy - size * 0.5,
                    size,
                    size,
                ],
                sprite_uv(turns, false, false),
                [1.0, 1.0, 1.0, alpha],
            );
        }
    }
}

pub(crate) fn update_reticle(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    let presentation = net.local_presentation();
    let mut renderer = ReticleRenderer {
        hud_images: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
        ads_latch: &mut hud.reticle_ads_latch,
        sprites: &mut hud.reticle_sprites,
        cameras: &scene.active_camera,
        started: &frame.life_started,
        started_cursor: &mut hud.reticle_life_cursor,
        view: &frame.view_subject,
    };
    renderer.begin_frame(presentation.client_id().0);
    if !hud.surface.is_ready() {
        renderer.hide();
        return;
    }
    let Some(ps) = presentation.player() else {
        renderer.hide();
        return;
    };
    if !crate::gameplay_hud_visible(&presentation) || ps.pm_type >= playerstate_iw4::PM_TYPE_DEAD {
        renderer.hide();
        return;
    }

    renderer.track_ads(ps.f_weapon_pos_frac);

    let viewmodel_index = get_viewmodel_weapon_index(ps);
    let Some(weapons) = assets.weapons else {
        diag::warn_once!(Ui, "no weapon catalog is loaded");
        renderer.hide();
        return;
    };
    let Some(facts) = weapons
        .snapshot_weapon(viewmodel_index)
        .ok()
        .and_then(|weapon| weapon.hud_facts())
    else {
        diag::warn_once!(
            Ui,
            "viewmodel weapon index {viewmodel_index} is not in the catalog"
        );
        renderer.hide();
        return;
    };

    let mantle_inactive = is_weapon_inactive(ps, true);
    let rendering_third_person =
        renderer.rendering_third_person(&presentation, &frame.settings, ps);
    let gate = HipCrosshairGate {
        rendering_third_person,
        e_flags: ps.e_flags,
        other_flags: ps.other_flags,
        viewmodel_weapon_index: viewmodel_index as i32,
        flashbanged: is_flashbanged(
            net.frame_clock.time(),
            ps.shellshock_time,
            ps.shellshock_duration,
            presentation
                .shellshock()
                .map_or(SCREEN_BLEND_BLURRED, |shock| shock.screen_type),
        ) != 0,
        draw_hud: crate::gameplay_hud_visible(&presentation),
        dvars_allow: presentation.snapshot().is_none_or(|snapshot| {
            snapshot
                .meta
                .script_dvars(presentation.client_id())
                .int("cg_drawCrosshair")
                .unwrap_or(1)
                != 0
        }),
        f_weapon_pos_frac: ps.f_weapon_pos_frac,
        cg_draw_gun: true,

        bob_gate: should_apply_view_org_bob(
            false,
            ps.pm_type,
            ps.other_flags,
            ps.link_flags,
            ps.e_flags,
            ps.f_weapon_pos_frac,
            facts.overlay_reticle,
        ),
        weaponstate_primary: ps.weaponstate_primary,
        weaponstate_secondary: ps.weaponstate_secondary,
        last_weapon_hand: ps.last_weapon_hand,
        mantle_weapon_inactive: mantle_inactive,
    };
    if !hip_crosshair_visible(&gate) {
        renderer.hide();
        return;
    }

    renderer.render(
        &hud.surface,
        &net.viewweapon_aim,
        ps,
        &facts,
        weapons.registry(),
        viewmodel_index,
    );
}

struct SlotResolution {
    slot: &'static str,

    authored: bool,
    image: SlotImage,
}

enum SlotImage {
    Unnamed,

    Drawn(TextureHandle),

    Missing { name: String, miss: &'static str },
}

impl SlotResolution {
    fn handle(&self) -> Option<TextureHandle> {
        match &self.image {
            SlotImage::Drawn(handle) => Some(handle.clone()),
            SlotImage::Unnamed | SlotImage::Missing { .. } => None,
        }
    }
}

fn resolve_slot(
    slot: &'static str,
    authored: bool,
    name: &Option<String>,
    namespace: asset_core::FamilyId,
    hud_images: &mut HudImages,
    gpu: &HudGpuAccess,
) -> SlotResolution {
    let image = match name.as_deref() {
        None => SlotImage::Unnamed,
        Some(name) => {
            match hud_images.get_sampled_native(namespace, name, HudSampling::Data, None, gpu) {
                Some(handle) => SlotImage::Drawn(handle),
                None => SlotImage::Missing {
                    name: name.to_owned(),
                    miss: hud_images.miss_reason(),
                },
            }
        }
    };
    SlotResolution {
        slot,
        authored,
        image,
    }
}

fn material_gap_cause(center: &SlotResolution, side: &SlotResolution) -> Option<String> {
    slot_gap_cause(center).or_else(|| slot_gap_cause(side))
}

fn slot_gap_cause(resolution: &SlotResolution) -> Option<String> {
    if !resolution.authored {
        return None;
    }
    match &resolution.image {
        SlotImage::Drawn(_) => None,
        SlotImage::Unnamed => Some(format!(
            "the {slot} material names no image",
            slot = resolution.slot
        )),
        SlotImage::Missing { name, miss } => Some(format!(
            "{slot} image `{name}` is {miss}",
            slot = resolution.slot,
            name = name.clone(),
            miss = *miss
        )),
    }
}
