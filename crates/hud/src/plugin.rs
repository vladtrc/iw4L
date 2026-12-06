use std::time::Instant;

use frame::AppScreen;

use crate::blood::{BloodGpuJob, update_blood_overlay};
use crate::compass::update_compass;
use crate::flash::{FlashGpuJob, update_flash_whiteout};
use crate::gpu_list::{self, HudTessPass};
use crate::hud_elems::update_hud_elems;
use crate::images::HudGpuAccess;
use crate::iris::update_iris;
use crate::killcam_skip::update_killcam_skip;
use crate::killfeed::update_killfeed;
use crate::mantle_hint::update_mantle_hint;
use crate::playercard::update_playercard;
use crate::reticle::update_reticle;
use crate::scorebar::update_scorebar;
use crate::scoreboard::update_scoreboard;
use crate::splash::update_splash;
use crate::state::{HudAssets, HudState};
use crate::targetmap::update_targetmap;
use crate::weaponbar::update_weaponbar;

pub fn update_surfaces_and_primary(
    frame: &mut frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &mut net::NetState,
    hud: &mut HudState,
    assets: HudAssets<'_>,
) {
    let live = frame.in_match();
    if !live {
        net.svc_card_slots.clear();
        net.svc_open_menus.clear();
        net.svc_objectives.clear();
    }
    hud_surfaces_open(hud);
    crate::surface::update_hud_surface(frame.window.as_ref(), &mut hud.surface);
    if live {
        update_reticle(frame, scene, net, hud, assets);
    }
    hud_stage_close::<0>(hud, &mut net.update_phase_census);
    if live {
        update_iris(scene, net, hud, assets);
    }
    hud_stage_close::<1>(hud, &mut net.update_phase_census);
    if live {
        update_blood_overlay(frame, scene, net, hud);
    }
    hud_stage_close::<2>(hud, &mut net.update_phase_census);
    if live {
        update_flash_whiteout(frame, scene, net, hud);
    }
    hud_stage_close::<3>(hud, &mut net.update_phase_census);
    if live {
        update_compass(frame, scene, net, hud, assets);
    }
    hud_stage_close::<4>(hud, &mut net.update_phase_census);
    if live {
        update_playercard(frame, scene, net, hud, assets);
        update_weaponbar(frame, scene, net, hud, assets);
    }
    hud_stage_close::<5>(hud, &mut net.update_phase_census);
    if live {
        crate::campaign_controls::update(frame, scene, net, hud, assets);
        crate::campaign_objectives::run_update(frame, scene, net, hud, assets);
    }
}

pub fn update_secondary(
    frame: &mut frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &mut net::NetState,
    hud: &mut HudState,
    assets: HudAssets<'_>,
) {
    let live = frame.in_match();
    if live {
        update_scorebar(frame, scene, net, hud, assets);
        update_splash(frame, scene, net, hud, assets);
        update_killfeed(frame, scene, net, hud, assets);
    } else {
        net.svc_game_notifies.clear();
    }
    update_scoreboard(frame, scene, net, hud, assets);
    update_killcam_skip(frame, scene, net, hud, assets);
    if live {
        crate::emp_static::update(frame, scene, net, hud, assets);
    }
    update_mantle_hint(scene, net, hud, assets);
    if live {
        crate::breath_hint::update(frame, scene, net, hud, assets);
        crate::use_hint::update(frame, scene, net, hud, assets);
        update_hud_elems(frame, scene, net, hud, assets);
    }
    update_targetmap(frame, scene, net, hud, assets);
    if live {
        crate::damage_direction::update(frame, net, hud, assets);
    }
    crate::menus::update_script_menus(frame, scene, net, hud, assets);
    crate::menus::sync_campaign_pause(frame, hud);
}

pub fn update_connection_notice(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &mut net::NetState,
    hud: &mut HudState,
    assets: HudAssets<'_>,
) {
    if frame.in_match() {
        crate::connection_notice::update(scene, net, hud, assets);
    }
    hud_stage_close::<7>(hud, &mut net.update_phase_census);
}

pub fn update_overhead_and_flush(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &mut net::NetState,
    hud: &mut HudState,
    assets: HudAssets<'_>,
) {
    let _body = perf::span!("hud_overhead_and_flush_body", "iw4l.frame");
    if frame.in_match() {
        crate::overhead_names::update_overhead_names(frame, scene, net, hud, assets);
    }
    flush_hud_frame(frame, scene, hud);
    hud_stage_close::<8>(hud, &mut net.update_phase_census);
    hud_surfaces_close(hud, &mut net.update_phase_census);
    hide_tess_when_hud_hidden(frame, hud);
}

pub fn update_ui_open(frame: &frame::FrameState, hud: &mut HudState, assets: HudAssets<'_>) {
    hud_stamp_open(hud);
    sync_games_root(frame, hud, assets);
    sync_map_zone_tree(frame, hud);
}

pub fn update_ui_setup(
    frame: &frame::FrameState,
    scene: &mut render_frontend::scene::RenderSceneState,
    net: &mut net::NetState,
    hud: &mut HudState,
    assets: HudAssets<'_>,
) {
    sync_zone_atlases(frame, hud, assets);
    warm_hud_images(scene, hud, assets);
    sync_frontend_camera(frame, scene);
    hud_stamp_setup(hud, &mut net.update_phase_census);
}

pub fn update_ui_visibility(
    frame: &frame::FrameState,
    net: &mut net::NetState,
    hud: &mut HudState,
) {
    hud_stamp_deferred(hud, &mut net.update_phase_census);
    sync_hud_visibility(frame, hud);
    hud_stamp_visibility(hud, &mut net.update_phase_census);
}

fn hud_root_should_show(screen: AppScreen, ui_draw: bool) -> bool {
    matches!(screen, AppScreen::InGame | AppScreen::ClassSelect) && ui_draw
}

fn hide_tess_when_hud_hidden(frame: &frame::FrameState, hud: &mut HudState) {
    if hud.root_visible.0 == Some(1) || frame.screen == AppScreen::MainMenu {
        return;
    }
    hud.gpu_frame.clear_geometry();
    hud.gpu_frame.visible = false;

    hud.rasters.mark_hidden();
}

pub(crate) fn flush_hud_frame(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    hud: &mut HudState,
) {
    let _body = gpu_list::TessBody::open();
    let mut writer = gpu_list::HudTessWriter {
        surface: &hud.surface,
        hud_images: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
        frame: &mut hud.gpu_frame,
    };
    writer.begin_frame();
    if !writer.is_ready() {
        return;
    }
    let in_match = frame.lifecycle.scope == frame::MatchScope::Live;
    if in_match {
        writer.set_saved_screen_sequence(hud.flash_latch.save_sequence);
        if hud.flash_job == FlashGpuJob::Write && !hud.flash_latch.packed.is_empty() {
            writer.append_packed(&hud.flash_latch.saved);
            writer.append_packed(&hud.flash_latch.packed);
        }
    }
    let pass = &mut hud.pass;
    let rasters = &mut hud.rasters;
    writer.apply(
        std::mem::take(&mut pass.overhead_names),
        &mut rasters.overhead_names,
    );
    writer.apply(
        std::mem::take(&mut pass.campaign_objectives),
        &mut rasters.campaign_objectives,
    );
    writer.apply(std::mem::take(&mut pass.compass), &mut rasters.compass);
    writer.apply(std::mem::take(&mut pass.scorebar), &mut rasters.scorebar);
    writer.apply(std::mem::take(&mut pass.weaponbar), &mut rasters.weaponbar);
    writer.apply(std::mem::take(&mut pass.splash), &mut rasters.splash);
    writer.apply(std::mem::take(&mut pass.killfeed), &mut rasters.killfeed);
    writer.apply(
        std::mem::take(&mut pass.campaign_controls),
        &mut rasters.campaign_controls,
    );
    writer.apply(
        std::mem::take(&mut pass.killcam_skip),
        &mut rasters.killcam_skip,
    );
    writer.apply(
        std::mem::take(&mut pass.playercard),
        &mut rasters.playercard,
    );
    writer.apply(
        std::mem::take(&mut pass.scoreboard),
        &mut rasters.scoreboard,
    );
    writer.apply(
        std::mem::take(&mut pass.emp_static),
        &mut rasters.emp_static,
    );
    writer.apply(
        std::mem::take(&mut pass.mantle_hint),
        &mut rasters.mantle_hint,
    );
    writer.apply(
        std::mem::take(&mut pass.breath_hint),
        &mut rasters.breath_hint,
    );
    writer.apply(std::mem::take(&mut pass.use_hint), &mut rasters.use_hint);
    writer.apply(std::mem::take(&mut pass.hud_elems), &mut rasters.hud_elems);
    writer.apply(
        std::mem::take(&mut pass.hud_elems_back),
        &mut rasters.hud_elems_back,
    );
    writer.apply(std::mem::take(&mut pass.targetmap), &mut rasters.targetmap);
    if matches!(hud.blood_job, BloodGpuJob::Show | BloodGpuJob::Write) {
        writer.append_packed(&hud.blood_latch.packed);
    }
    writer.apply(
        std::mem::take(&mut pass.damage_direction),
        &mut rasters.damage_direction,
    );
    writer.apply(
        std::mem::take(&mut pass.script_menus),
        &mut rasters.script_menus,
    );
    writer.apply(
        std::mem::take(&mut pass.connection_notice),
        &mut rasters.connection_notice,
    );
    if in_match {
        writer.append_packed(&hud.reticle_sprites.0);
        writer.append_packed(&hud.iris_sprites.0);
    }
}

fn sync_games_root(frame: &frame::FrameState, hud: &mut HudState, assets: HudAssets<'_>) {
    if let Some(publication) = assets.ui_images {
        hud.images.adopt_ui_images(&publication.0);
    }
    let Some(identity) = frame.launch_identity.as_deref() else {
        return;
    };
    if identity.games_root.as_os_str().is_empty() {
        return;
    }
    hud.images.set_games_root(&identity.games_root);
}

fn sync_map_zone_tree(frame: &frame::FrameState, hud: &mut HudState) {
    let Ok(zone_ff) = frame.launch_report.zone_ff.as_ref() else {
        return;
    };
    hud.images.adopt_map_zone(zone_ff);
}

fn sync_zone_atlases(frame: &frame::FrameState, hud: &mut HudState, assets: HudAssets<'_>) {
    let catalog = assets
        .session
        .and_then(|state| state.campaign.as_ref())
        .map(|c| c.0.as_ref())
        .or(assets.frontend.map(|content| &content.menus));
    match catalog {
        Some(catalog) => hud.images.install_zone_catalog(
            catalog,
            frame
                .match_runtime_profile
                .as_ref()
                .map_or(Default::default(), |profile| profile.0),
        ),
        None if hud.images.zone_installed() => hud.images.clear_zone_catalog(),
        None => {}
    }
}

fn warm_hud_images(
    scene: &render_frontend::scene::RenderSceneState,
    hud: &mut HudState,
    assets: HudAssets<'_>,
) {
    let catalog = assets
        .session
        .and_then(|state| state.campaign.as_ref())
        .map(|c| c.0.as_ref())
        .or(assets.frontend.map(|content| &content.menus));
    let gpu = HudGpuAccess::from_scene(scene);
    hud.images.warm_present_stems(&gpu, catalog, assets.compass);
}

fn sync_frontend_camera(frame: &frame::FrameState, scene: &mut render_frontend::scene::RenderSceneState) {
    if frame.screen == AppScreen::MainMenu && frame.lifecycle.scope == frame::MatchScope::Absent {
        if scene.cameras.frontend.is_none() {
            scene.cameras.frontend = Some(render_frontend::scene::OverlayCameraSlot::scene_3d(
                render_frontend::scene::camera_state::CameraState {
                    order: -1,
                    ..Default::default()
                },
                render_frontend::scene::NativeMsaa::Off,
                true,
                true,
            ));
        }
    } else {
        scene.cameras.frontend = None;
    }
}

fn sync_hud_visibility(frame: &frame::FrameState, hud: &mut HudState) {
    let show = frame.hud_draw.0 && hud_root_should_show(frame.screen, frame.ui_draw.0);
    hud.root_visible.0 = Some(i32::from(show));
}

#[derive(Default)]
pub(crate) struct HudPresentStamp(Option<Instant>);

fn hud_stamp_open(hud: &mut HudState) {
    hud.present_stamp.0 = Some(Instant::now());
}

fn hud_stamp_setup(hud: &mut HudState, census: &mut net::UpdatePhaseCensus) {
    let now = Instant::now();
    census.hud_root_setup_ms = hud
        .present_stamp
        .0
        .map(|t| (now - t).as_secs_f32() * 1000.0);
    hud.present_stamp.0 = Some(now);
}

fn hud_stamp_deferred(hud: &mut HudState, census: &mut net::UpdatePhaseCensus) {
    let now = Instant::now();
    census.present_apply_deferred_ms = hud
        .present_stamp
        .0
        .map(|t| (now - t).as_secs_f32() * 1000.0);
    hud.present_stamp.0 = Some(now);
}

fn hud_stamp_visibility(hud: &HudState, census: &mut net::UpdatePhaseCensus) {
    let now = Instant::now();
    census.hud_visibility_ms = hud
        .present_stamp
        .0
        .map(|t| (now - t).as_secs_f32() * 1000.0);
}

fn hud_surfaces_open(hud: &mut HudState) {
    let now = Instant::now();
    hud.present_stamp.0 = Some(now);
    hud.stage_stamp.0 = Some(now);
    hud.pass = HudTessPass::default();
}

#[derive(Default)]
pub(crate) struct HudStageStamp(Option<Instant>);

fn hud_stage_close<const N: usize>(hud: &mut HudState, census: &mut net::UpdatePhaseCensus) {
    let now = Instant::now();
    if let Some(t) = hud.stage_stamp.0 {
        census.hud_stage_ms[N] = Some((now - t).as_secs_f32() * 1000.0);
    }
    hud.stage_stamp.0 = Some(now);
}

fn hud_surfaces_close(hud: &HudState, census: &mut net::UpdatePhaseCensus) {
    let now = Instant::now();
    census.hud_surfaces_ms = hud
        .present_stamp
        .0
        .map(|t| (now - t).as_secs_f32() * 1000.0);
    let (body_ms, jobs) = gpu_list::take_tess_body_cost();
    census.hud_tess_body_ms = Some(body_ms);
    census.hud_tess_jobs = Some(jobs);
}
