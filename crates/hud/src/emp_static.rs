use playerstate_iw4::other_flags;

use crate::draw2d::{Draw2dCmd, Draw2dList, Draw2dOp, Draw2dProvenance, tessellate};
use crate::gpu_list::TessJob;
use crate::images::{HudGpuAccess, HudImageLoader};

const EMP_STATIC_VIS: &str = "op 16 op 138 op 1";

pub(crate) fn update(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    hud.pass.emp_static = TessJob::Hide;
    let presentation = net.local_presentation();
    if !hud.surface.is_ready() || frame.view_subject.in_killcam() {
        return;
    }
    if !presentation
        .player()
        .is_some_and(|ps| ps.other_flags & other_flags::EMP_JAMMED != 0)
    {
        return;
    }
    let Some(item) = assets
        .frontend
        .map(|content| &content.menus)
        .and_then(|catalog| {
            catalog
                .get("hud_fullscreen")?
                .items
                .iter()
                .find(|item| item.vis_exp == EMP_STATIC_VIS && !item.background.is_empty())
        })
    else {
        return;
    };
    let rect = hud.surface.apply_rect(
        item.rect.x,
        item.rect.y,
        item.rect.w,
        item.rect.h,
        i32::from(item.rect.horz_align),
        i32::from(item.rect.vert_align),
    );
    let mut hud_images = HudImageLoader {
        cache: &mut hud.images,
        gpu: HudGpuAccess::from_scene(scene),
    };
    if hud_images
        .load(crate::images::HUD_CHROME_NAMESPACE, &item.background)
        .is_none()
    {
        return;
    }
    let list = Draw2dList {
        cmds: vec![Draw2dCmd {
            material_namespace: crate::images::HUD_CHROME_NAMESPACE,
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: rect.h,
            s0: 0.0,
            t0: 0.0,
            s1: 1.0,
            t1: 1.0,
            color: item.fore_color,
            material: item.background.clone(),
            op: Draw2dOp::StretchPic,
            provenance: Draw2dProvenance::CgDraw { site: "emp_static" },
            layer: 0,
        }],
    };
    let (quads, _) = tessellate(&list);
    if !quads.is_empty() {
        hud.pass.emp_static = TessJob::Quads(quads);
    }
}
