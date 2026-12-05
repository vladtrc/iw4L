use frame::ScopeApp;
use render_scene::camera_state::{Camera, Camera3d};
use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::{AppScreen, LaunchIdentity, LaunchReport, LifeFrontPublished, LifeStarted, UiDraw};
use net::{ClientSet, UpdatePhaseCensus};

use crate::blood::{BloodGpuJob, BloodOverlayLatch, HudRootVisible, update_blood_overlay};
use crate::compass::update_compass;
use crate::flash::{FlashGpuJob, FlashWhiteoutLatch, update_flash_whiteout};
use crate::gpu_list::{self, HudTessPass};
use crate::hud_elems::update_hud_elems;
use crate::images::HudImages;
use crate::iris::{IrisLetterboxFill, IrisSprites, update_iris};
use crate::killcam_skip::update_killcam_skip;
use crate::killfeed::{KillfeedWindow, update_killfeed};
use crate::mantle_hint::update_mantle_hint;
use crate::playercard::{PlayerCardCache, UiLocalVars, update_playercard};
use crate::reticle::{ReticleAdsLatch, ReticleSprites, update_reticle};
use crate::scorebar::update_scorebar;
use crate::scoreboard::update_scoreboard;
use crate::splash::{PendingSplash, SplashSlots, update_splash};
use crate::targetmap::update_targetmap;
use crate::weaponbar::update_weaponbar;

pub struct HudPlugin;

impl Plugin for HudPlugin {
    fn build(&self, app: &mut App) {
        app.on_scope_exit(frame::MatchScope::Live, |world| {
            world
                .run_system_cached(release_hud_publication)
                .expect("lifecycle release_hud_publication");
        });
        crate::gpu_list::register(app);
        let _ = crate::scorebar::milliseconds();
        app.init_resource::<frame::HudDraw>()
            .init_resource::<HudImages>()
            .init_resource::<ReticleAdsLatch>()
            .init_resource::<ReticleSprites>()
            .init_resource::<IrisSprites>()
            .init_resource::<IrisLetterboxFill>()
            .init_resource::<BloodOverlayLatch>()
            .scoped::<crate::damage_direction::DamageDirections>(frame::Timeline::Live)
            .init_resource::<BloodGpuJob>()
            .scoped::<FlashWhiteoutLatch>(frame::Timeline::Live)
            .scoped::<FlashGpuJob>(frame::Timeline::Live)
            .scoped::<PendingSplash>(frame::Timeline::Live)
            .scoped::<SplashSlots>(frame::Timeline::Live)
            .scoped::<KillfeedWindow>(frame::Timeline::Live)
            .scoped::<PlayerCardCache>(frame::MatchScope::Live)
            .scoped::<UiLocalVars>(frame::MatchScope::Live)
            .init_resource::<crate::playercard::FrontendLocalVars>()
            .init_resource::<HudRootVisible>()
            .init_resource::<gpu_list::HudRasterCache>()
            .scoped::<crate::compass::CompassPingLatch>(frame::Timeline::Live)
            .init_resource::<crate::surface::Hud2dSurface>()
            .init_resource::<HudPresentStamp>()
            .init_resource::<HudStageStamp>()
            .init_resource::<crate::expr_cache::MenuExprCache>()
            .scoped::<crate::hudelem::HudElemSoundLatch>(frame::Timeline::Live)
            .scoped::<crate::menus::ScriptMenus>(frame::MatchScope::Live)
            .init_resource::<crate::menus::FrontendMenus>()
            .add_message::<net::SvcCardSlotCmd>()
            .add_message::<net::SvcOpenMenuCmd>();

        frame::register_ui_contracts(app);
        crate::overhead_names::register(app);
        crate::campaign_objectives::register(app);
        crate::campaign_controls::register(app);
        app.add_message::<LifeStarted>()
            .add_observer(crate::killfeed::obituary)
            .add_systems(
                Update,
                (
                    hud_stamp_open,
                    sync_games_root,
                    sync_map_zone_tree,
                    sync_zone_atlases,
                    warm_hud_images,
                    sync_frontend_camera,
                    hud_stamp_setup,
                    ApplyDeferred,
                    hud_stamp_deferred,
                    sync_hud_visibility,
                    hud_stamp_visibility,
                )
                    .chain()
                    .in_set(ClientSet::Ui),
            )
            .add_systems(
                Update,
                (
                    (
                        (
                            hud_surfaces_open,
                            crate::surface::update_hud_surface,
                            update_reticle.in_set(frame::InMatch),
                            hud_stage_close::<0>,
                            update_iris.in_set(frame::InMatch),
                            hud_stage_close::<1>,
                            update_blood_overlay.in_set(frame::InMatch),
                            hud_stage_close::<2>,
                            update_flash_whiteout
                                .in_set(frame::InMatch)
                                .after(frame::ScreenEffectsPublished),
                            hud_stage_close::<3>,
                            update_compass.in_set(frame::InMatch),
                            hud_stage_close::<4>,
                            update_playercard.in_set(frame::InMatch),
                            update_weaponbar.in_set(frame::InMatch),
                            hud_stage_close::<5>,
                        )
                            .chain(),
                        (
                            update_scorebar.in_set(frame::InMatch),
                            update_splash.in_set(frame::InMatch),
                            update_killfeed.in_set(frame::InMatch),
                            update_scoreboard,
                            update_killcam_skip,
                            crate::emp_static::update.in_set(frame::InMatch),
                            update_mantle_hint,
                            crate::breath_hint::update.in_set(frame::InMatch),
                            crate::use_hint::update.in_set(frame::InMatch),
                            update_hud_elems.in_set(frame::InMatch),
                            update_targetmap,
                            crate::damage_direction::update.in_set(frame::InMatch),
                            crate::menus::update_script_menus,
                            crate::menus::sync_campaign_pause,
                            crate::connection_notice::update.in_set(frame::InMatch),
                            hud_stage_close::<7>,
                        )
                            .chain(),
                    )
                        .chain(),
                    (hud_stage_close::<8>, hud_surfaces_close).chain(),
                )
                    .chain()
                    .in_set(LifeFrontPublished),
            )
            .add_systems(
                Update,
                flush_hud_frame
                    .after(hud_stage_close::<7>)
                    .before(hud_stage_close::<8>)
                    .in_set(LifeFrontPublished),
            )
            .add_systems(
                Update,
                hide_tess_when_hud_hidden
                    .after(hud_surfaces_close)
                    .in_set(LifeFrontPublished),
            );
    }
}

fn hud_root_should_show(screen: AppScreen, ui_draw: bool) -> bool {
    matches!(screen, AppScreen::InGame | AppScreen::ClassSelect) && ui_draw
}

fn hide_tess_when_hud_hidden(
    root: Res<HudRootVisible>,
    screen: Res<AppScreen>,
    mut frame: ResMut<crate::gpu_list::HudTessGpuFrame>,
    mut rasters: ResMut<gpu_list::HudRasterCache>,
) {
    if root.0 == Some(1) || *screen == AppScreen::MainMenu {
        return;
    }
    frame.clear_geometry();
    frame.visible = false;

    rasters.mark_hidden();
}

pub(crate) fn flush_hud_frame(
    mut writer: gpu_list::HudTessWriter,
    mut pass: ResMut<HudTessPass>,
    mut rasters: ResMut<gpu_list::HudRasterCache>,
    blood: Res<BloodOverlayLatch>,
    blood_job: Res<BloodGpuJob>,
    flash: Option<Res<FlashWhiteoutLatch>>,
    flash_job: Option<Res<FlashGpuJob>>,
    reticle: Res<ReticleSprites>,
    iris: Res<IrisSprites>,
    scope: Res<frame::LifecycleState>,
) {
    let _body = gpu_list::TessBody::open();
    writer.begin_frame();
    if !writer.is_ready() {
        return;
    }
    let in_match = scope.scope == frame::MatchScope::Live;
    if in_match && let (Some(flash), Some(job)) = (flash, flash_job) {
        writer.set_saved_screen_sequence(flash.save_sequence);
        if *job == FlashGpuJob::Write && !flash.packed.is_empty() {
            writer.append_packed(&flash.saved);
            writer.append_packed(&flash.packed);
        }
    }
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
    if matches!(*blood_job, BloodGpuJob::Show | BloodGpuJob::Write) {
        writer.append_packed(&blood.packed);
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
        writer.append_packed(&reticle.0);
        writer.append_packed(&iris.0);
    }
}

fn sync_games_root(
    mut hud_images: ResMut<HudImages>,
    identity: Option<Res<LaunchIdentity>>,
    publication: Option<Res<frame::FrameValue<assets::ActiveUiImages>>>,
) {
    if let Some(publication) = publication {
        hud_images.adopt_ui_images(&publication.0);
    }
    let Some(identity) = identity else {
        return;
    };
    if identity.games_root.as_os_str().is_empty() {
        return;
    }
    hud_images.set_games_root(&identity.games_root);
}

fn sync_map_zone_tree(mut hud_images: ResMut<HudImages>, report: Option<Res<LaunchReport>>) {
    let Some(report) = report else {
        return;
    };
    let Ok(zone_ff) = report.zone_ff.as_ref() else {
        return;
    };
    hud_images.adopt_map_zone(zone_ff);
}

fn sync_zone_atlases(
    catalog: Option<Res<frame::FrameValue<assets::FrontendContent>>>,
    campaign: Option<Res<frame::FrameValue<assets::SessionPresentation>>>,
    profile: Option<Res<frame::MatchRuntimeProfile>>,
    mut hud_images: ResMut<HudImages>,
) {
    let catalog = campaign
        .as_deref()
        .and_then(|state| state.campaign.as_ref())
        .map(|c| c.0.as_ref())
        .or(catalog.as_deref().map(|content| &content.menus));
    match catalog {
        Some(catalog) => hud_images.install_zone_catalog(
            catalog,
            profile
                .as_ref()
                .map_or(Default::default(), |profile| profile.0),
        ),
        None if hud_images.zone_installed() => hud_images.clear_zone_catalog(),
        None => {}
    }
}

fn warm_hud_images(
    catalog: Option<Res<frame::FrameValue<assets::FrontendContent>>>,
    campaign: Option<Res<frame::FrameValue<assets::SessionPresentation>>>,
    compass: Option<Res<frame::FrameValue<assets::SessionCompass>>>,
    mut hud_images: ResMut<HudImages>,
    gpu: crate::images::HudGpuAccess,
) {
    let catalog = campaign
        .as_deref()
        .and_then(|state| state.campaign.as_ref())
        .map(|c| c.0.as_ref())
        .or(catalog.as_deref().map(|content| &content.menus));
    hud_images.warm_present_stems(&gpu, catalog, compass.as_ref().map(|c| &c.value));
}

#[derive(Component)]
struct FrontendCamera;

fn sync_frontend_camera(
    mut commands: Commands,
    screen: Res<AppScreen>,
    scope: Res<frame::LifecycleState>,
    cameras: Query<Entity, With<FrontendCamera>>,
) {
    if *screen == AppScreen::MainMenu && scope.scope == frame::MatchScope::Absent {
        if cameras.is_empty() {
            commands.spawn((
                FrontendCamera,
                Camera3d::default(),
                frame::DisplayEncodedCamera,
                Camera(render_scene::camera_state::CameraState {
                    order: -1,
                    ..Default::default()
                }),
                render_scene::NativeMsaa::Off,
                frame::UiCamera,
            ));
        }
    } else {
        for camera in &cameras {
            commands.entity(camera).despawn();
        }
    }
}

fn sync_hud_visibility(
    screen: Res<AppScreen>,
    ui_draw: Option<Res<UiDraw>>,
    hud_draw: Res<frame::HudDraw>,
    mut visible: ResMut<HudRootVisible>,
) {
    let ui_on = ui_draw.is_some_and(|d| d.0);
    let show = hud_draw.0 && hud_root_should_show(*screen, ui_on);
    visible.0 = Some(i32::from(show));
}

#[derive(Resource, Default)]
struct HudPresentStamp(Option<Instant>);

fn hud_stamp_open(mut stamp: ResMut<HudPresentStamp>) {
    stamp.0 = Some(Instant::now());
}

fn hud_stamp_setup(mut stamp: ResMut<HudPresentStamp>, mut census: ResMut<UpdatePhaseCensus>) {
    let now = Instant::now();
    census.hud_root_setup_ms = stamp.0.map(|t| (now - t).as_secs_f32() * 1000.0);
    stamp.0 = Some(now);
}

fn hud_stamp_deferred(mut stamp: ResMut<HudPresentStamp>, mut census: ResMut<UpdatePhaseCensus>) {
    let now = Instant::now();
    census.present_apply_deferred_ms = stamp.0.map(|t| (now - t).as_secs_f32() * 1000.0);
    stamp.0 = Some(now);
}

fn hud_stamp_visibility(stamp: Res<HudPresentStamp>, mut census: ResMut<UpdatePhaseCensus>) {
    let now = Instant::now();
    census.hud_visibility_ms = stamp.0.map(|t| (now - t).as_secs_f32() * 1000.0);
}

fn hud_surfaces_open(
    mut stamp: ResMut<HudPresentStamp>,
    mut split: ResMut<HudStageStamp>,
    mut pass: ResMut<HudTessPass>,
) {
    let now = Instant::now();
    stamp.0 = Some(now);
    split.0 = Some(now);
    *pass = HudTessPass::default();
}

#[derive(Resource, Default)]
struct HudStageStamp(Option<Instant>);

fn hud_stage_close<const N: usize>(
    mut split: ResMut<HudStageStamp>,
    mut census: ResMut<UpdatePhaseCensus>,
) {
    let now = Instant::now();
    if let Some(t) = split.0 {
        census.hud_stage_ms[N] = Some((now - t).as_secs_f32() * 1000.0);
    }
    split.0 = Some(now);
}

fn hud_surfaces_close(stamp: Res<HudPresentStamp>, mut census: ResMut<UpdatePhaseCensus>) {
    let now = Instant::now();
    census.hud_surfaces_ms = stamp.0.map(|t| (now - t).as_secs_f32() * 1000.0);
    // Two different quantities, published side by side on purpose: the line
    // above is the gap between two systems, and the tess bodies below ran
    // inside part of it. Whatever else the executor put in that gap is the
    // difference, and naming it is the point.
    let (body_ms, jobs) = gpu_list::take_tess_body_cost();
    census.hud_tess_body_ms = Some(body_ms);
    census.hud_tess_jobs = Some(jobs);
}

fn release_hud_publication(
    mut rasters: ResMut<gpu_list::HudRasterCache>,
    mut frame: ResMut<crate::gpu_list::HudTessGpuFrame>,
    mut blood: ResMut<BloodGpuJob>,
    flash: Option<ResMut<FlashGpuJob>>,
    mut reticle: ResMut<ReticleSprites>,
    mut iris: ResMut<IrisSprites>,
    mut iris_fill: ResMut<IrisLetterboxFill>,
) {
    *reticle = Default::default();
    *iris = Default::default();
    *iris_fill = Default::default();
    rasters.mark_hidden();
    *frame = Default::default();
    *blood = BloodGpuJob::Hide;
    if let Some(mut flash) = flash {
        *flash = FlashGpuJob::Hide;
    }
}
