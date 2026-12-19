use crate::chrome::{ChromeAssets, execute_chrome_menu, tessellate_with_catalog};
use crate::expr_host::{HudExprContext, RankScores};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess, HudImageLoader};
use crate::scorebar::milliseconds;

pub(crate) fn update_killcam_skip(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    hud.pass.killcam_skip = TessJob::Hide;
    let presentation = net.local_presentation();
    if !frame.view_subject.in_killcam() || !hud.surface.is_ready() {
        return;
    }
    let Some(snapshot) = presentation.snapshot() else {
        return;
    };
    let client = presentation.client_id();
    let Some(hud_kc) = snapshot.meta.for_client(client).and_then(|m| m.killcam_hud) else {
        return;
    };
    let Some(catalog) = assets.frontend.map(|content| &content.menus) else {
        diag::warn_once!(Ui, "MenuCatalog is not loaded; Font_s cannot be walked");
        return;
    };
    let Some(menu) = catalog.get("killcam_fullscreen") else {
        return;
    };
    let localize = assets.session.map(|state| &state.strings.0);
    let scores_open = crate::scoreboard::recorded_hold(snapshot, client)
        || net.action_input.client.kb.scores.active;
    let host = HudExprContext {
        menu: Some(menu),
        ms: milliseconds() as i32,
        in_killcam: true,
        game_ended: Some(hud_kc.final_kill),
        splitscreen_zero: true,
        scores_open,
        dvars: snapshot.meta.script_dvars(client),
        kind: Some(snapshot.meta.kind),
        localize,
        time_left: Some(0),
        rank_scores: RankScores::Zero,
        ..Default::default()
    };
    let chrome = execute_chrome_menu(
        menu,
        &host,
        &hud.surface,
        ChromeAssets {
            catalog: Some(catalog),
            localize,
        },
        &mut hud.expr_cache,
    );
    let mut hud_images = HudImageLoader {
        cache: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
    };
    for cmd in &chrome.list.cmds {
        let _ = hud_images.load(HUD_CHROME_NAMESPACE, &cmd.material);
    }
    let quads = tessellate_with_catalog(&chrome.list, Some(catalog));
    if !quads.is_empty() {
        hud.pass.killcam_skip = TessJob::Quads(quads);
    }
}
