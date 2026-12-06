use frame::{AppScreen, ViewSubject};
use hud_iw4::{
    HUD_BLOOD_OVERLAY_LERP_RATE_DEFAULT, blood_overlay_lerp, get_health_fraction,
    should_draw_blood_overlay,
};

use crate::draw2d::{Draw2dCmd, Draw2dList, Draw2dProvenance, tessellate};
use crate::gpu_list::{PackedList, pack_splatter_alt};
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess, HudSampling};

#[derive(Default, Clone, Debug)]
pub(crate) struct HudRootVisible(pub Option<i32>);

#[derive(Default)]
pub(crate) struct BloodOverlayLatch {
    intensity: f32,
    subject: Option<ViewSubject>,
    last_time: Option<i32>,
    pub(crate) packed: PackedList,
    last_gpu_intensity: Option<f32>,
    last_w: Option<f32>,
    last_h: Option<f32>,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BloodGpuJob {
    #[default]
    Idle,
    Hide,
    Show,
    Write,
}

fn hide(job: &mut BloodGpuJob, latch: &BloodOverlayLatch) {
    if !latch.packed.is_empty() {
        *job = BloodGpuJob::Hide;
    }
}

pub(crate) fn update_blood_overlay(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
) {
    let presentation = net.local_presentation();
    let client = presentation.client_id().0;
    let latch = &mut hud.blood_latch;
    let job = &mut hud.blood_job;
    *job = BloodGpuJob::Idle;
    for ev in frame.life_started.read(&mut hud.blood_life_cursor) {
        if ev.client == client {
            latch.intensity = 0.0;
        }
    }
    let now = net.frame_clock.time();
    if latch.subject != Some(frame.view_subject) || latch.last_time.is_some_and(|t| now < t) {
        latch.intensity = 0.0;
    }
    latch.subject = Some(frame.view_subject);
    latch.last_time = Some(now);

    let Some(ps) = presentation.player() else {
        latch.intensity = 0.0;
        hide(job, latch);
        return;
    };
    if !matches!(frame.screen, AppScreen::InGame) {
        latch.intensity = 0.0;
        hide(job, latch);
        return;
    }
    let in_killcam_hud_gate =
        frame.view_subject.in_killcam() && ps.kill_cam_entity != playerstate_iw4::ENTITYNUM_NONE;
    if !hud.surface.is_ready()
        || !should_draw_blood_overlay(true, frame.ui_draw.0, in_killcam_hud_gate, ps.pm_type)
    {
        hide(job, latch);
        return;
    }

    let health_frac = get_health_fraction(ps.health, ps.max_health, ps.pm_type);
    latch.intensity = blood_overlay_lerp(
        latch.intensity,
        health_frac,
        net.frame_clock.frametime(),
        HUD_BLOOD_OVERLAY_LERP_RATE_DEFAULT,
    );
    if latch.intensity == 0.0 {
        hide(job, latch);
        return;
    }
    let (win_w, win_h) = (hud.surface.width(), hud.surface.height());
    if !latch.packed.is_empty()
        && latch.last_gpu_intensity == Some(latch.intensity)
        && latch.last_w == Some(win_w)
        && latch.last_h == Some(win_h)
    {
        *job = BloodGpuJob::Show;
        return;
    }

    let binding = match hud.images.blood_material_binding() {
        Ok(binding) => binding,
        Err(detail) => {
            diag::warn_once!(Ui, "{detail}");
            hide(job, latch);
            return;
        }
    };
    let gpu = HudGpuAccess::from_scene(scene);
    let mut load = |name: &str, sampler| {
        let tex = hud.images.get_sampled_native(
            HUD_CHROME_NAMESPACE,
            name,
            HudSampling::Data,
            Some(sampler),
            &gpu,
        );
        if tex.is_none() {
            diag::warn_once!(
                Ui,
                "overlay image `{name}` is {miss}",
                name = name.to_owned(),
                miss = hud.images.miss_reason()
            );
        }
        tex
    };
    let Some(color) = load(binding.assets.color, binding.color_sampler) else {
        hide(job, latch);
        return;
    };
    let Some(mask) = load(binding.assets.mask, binding.mask_sampler) else {
        hide(job, latch);
        return;
    };

    let list = Draw2dList {
        cmds: vec![Draw2dCmd::stretch_pic(
            [0.0, 0.0, win_w, win_h],
            [1.0, 1.0, 1.0, latch.intensity],
            binding.assets.color.into(),
            HUD_CHROME_NAMESPACE,
            Draw2dProvenance::CgDraw {
                site: "blood_overlay",
            },
            0,
        )],
    };
    let Some(quad) = tessellate(&list).0.into_iter().next() else {
        hide(job, latch);
        return;
    };
    latch.packed = pack_splatter_alt(&quad, color, mask, binding.state);
    latch.last_w = Some(win_w);
    latch.last_h = Some(win_h);
    latch.last_gpu_intensity = Some(latch.intensity);
    *job = BloodGpuJob::Write;
}
