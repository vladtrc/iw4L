use frame::AppScreen;
use hud_iw4::{is_flashbanged, shellshock_flash_blend};

use crate::draw2d::{Draw2dCmd, Draw2dList, Draw2dProvenance, tessellate};
use crate::gpu_list::PackedList;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess, HudImageLoader};

const FLASH_WHITE_IMAGE: &str = "white";

#[derive(Default)]
pub(crate) struct FlashWhiteoutLatch {
    pub(crate) saved: PackedList,
    pub(crate) packed: PackedList,
    last_alpha: Option<(f32, f32)>,
    last_w: Option<f32>,
    last_h: Option<f32>,
    last_start: Option<i32>,
    pub(crate) save_sequence: u64,
    life_sequence: u64,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FlashGpuJob {
    #[default]
    Idle,
    Hide,
    Write,
}

fn hide(job: &mut FlashGpuJob, latch: &FlashWhiteoutLatch) {
    if !latch.packed.is_empty() {
        *job = FlashGpuJob::Hide;
    }
}

pub(crate) fn update_flash_whiteout(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
) {
    let presentation = net.local_presentation();
    let client = presentation.client_id().0;
    let latch = &mut hud.flash_latch;
    let job = &mut hud.flash_job;
    *job = FlashGpuJob::Idle;
    for ev in frame.life_started.read(&mut hud.flash_life_cursor) {
        if ev.client == client {
            latch.packed = PackedList::default();
            latch.saved = PackedList::default();
            latch.last_alpha = None;
            latch.last_start = None;
            latch.life_sequence = latch.life_sequence.wrapping_add(1);
        }
    }
    hud.gpu_frame.shellshock_screen = None;

    if !matches!(frame.screen, AppScreen::InGame) || !hud.surface.is_ready() {
        hide(job, latch);
        return;
    }
    let Some(ps) = presentation.player() else {
        hide(job, latch);
        return;
    };
    let effects = &frame.screen_effects_view;
    if !effects.ready || effects.suppressed {
        hide(job, latch);
        return;
    }
    let cg_time = net.frame_clock.time();
    if effects.blend_ms > 0 {
        hud.gpu_frame.shellshock_screen = Some(crate::gpu_list::ShellshockScreen {
            client,
            view_client: ps.kill_cam_client_num as u32,
            life_sequence: latch.life_sequence,
            authoritative_life: presentation
                .snapshot()
                .and_then(|s| s.meta.for_client(presentation.client_id()))
                .map_or(0, |meta| meta.life_sequence.0),
            time_ms: cg_time,
            blend_ms: effects.blend_ms,
        });
    }
    let Some(shock) = presentation.shellshock().filter(|_| effects.flashed) else {
        latch.last_start = None;
        hide(job, latch);
        return;
    };
    let remaining = is_flashbanged(
        cg_time,
        ps.shellshock_time,
        ps.shellshock_duration,
        shock.screen_type,
    );
    let Some((white, shot)) =
        shellshock_flash_blend(remaining, shock.white_fade_ms, shock.shot_fade_ms)
    else {
        latch.last_start = None;
        hide(job, latch);
        return;
    };
    if latch.last_start != Some(ps.shellshock_time) {
        latch.last_start = Some(ps.shellshock_time);
        latch.save_sequence = latch.save_sequence.wrapping_add(1);
        latch.last_alpha = None;
    }
    let (win_w, win_h) = (hud.surface.width(), hud.surface.height());
    let mut hud_images = HudImageLoader {
        cache: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
    };
    let Some(color) = hud_images.load(HUD_CHROME_NAMESPACE, FLASH_WHITE_IMAGE) else {
        diag::warn_once!(
            Ui,
            "flash white image `{name}` is {miss}",
            name = FLASH_WHITE_IMAGE.to_owned(),
            miss = hud_images.miss_reason()
        );
        hide(job, latch);
        return;
    };
    if !latch.packed.is_empty()
        && latch.last_alpha == Some((white, shot))
        && latch.last_w == Some(win_w)
        && latch.last_h == Some(win_h)
    {
        *job = FlashGpuJob::Write;
        return;
    }
    let full_screen = |alpha: f32, site: &'static str| {
        tessellate(&Draw2dList {
            cmds: vec![Draw2dCmd::stretch_pic(
                [0.0, 0.0, win_w, win_h],
                [1.0, 1.0, 1.0, alpha],
                FLASH_WHITE_IMAGE.into(),
                HUD_CHROME_NAMESPACE,
                Draw2dProvenance::CgDraw { site },
                0,
            )],
        })
        .0
        .into_iter()
        .next()
    };
    let (Some(saved_quad), Some(white_quad)) = (
        full_screen(shot, "flash_saved_screen"),
        full_screen(white, "flash_whiteout"),
    ) else {
        hide(job, latch);
        return;
    };
    latch.saved = crate::gpu_list::pack_saved_screen(&saved_quad, color.clone());
    latch.packed = crate::gpu_list::pack_modulate(&white_quad, color);
    latch.last_w = Some(win_w);
    latch.last_h = Some(win_h);
    latch.last_alpha = Some((white, shot));
    *job = FlashGpuJob::Write;
}
