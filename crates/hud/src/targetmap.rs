use net::LocationCursor;

use crate::chrome::{
    ChromeAssets, ChromeFrame, ChromeMenuAnim, ChromeMenuOverrides, ChromeMenuPainter,
    MenuVisOnError, OwnerDrawArgs, OwnerDrawPaint, tessellate_with_catalog,
};
use crate::compass::DrawableCompass;
use crate::draw2d::{Draw2dCmd, Draw2dOp, Draw2dProvenance, Draw2dQuad};
use crate::expr_host::{HudExprContext, RankScores};
use crate::gpu_list::TessJob;
use crate::images::{HUD_CHROME_NAMESPACE, HudGpuAccess};
use crate::scorebar::milliseconds;

const MENU: &str = "targetmap_fullscreen";
const OWNER_DRAW_MAP: i32 = 181;
const OWNER_DRAW_PLAYER: i32 = 183;
const OWNER_DRAW_SELECTOR: i32 = 186;
const OWNER_DRAW_UNITS: [i32; 4] = [182, 185, 188, 189];
const MAP_BORDER: f32 = 2.0;
const PLAYER_SIZE: f32 = 20.0;
const DEFAULT_RADIUS_FRACTION: f32 = 0.15;
const ARROW_MATERIAL: &str = "map_location_selector_arrow";
const ARROW_SIZE: f32 = 24.0;

fn full_map_rect(rect: &asset_game::MenuRect, world_size: [f32; 2]) -> [f32; 4] {
    let rect_aspect = rect.w / rect.h;
    let map_aspect = world_size[0] / world_size[1];
    let [mut x, mut y, mut w, mut h] = if rect_aspect >= map_aspect {
        let w = map_aspect / rect_aspect * rect.w;
        [rect.x + (rect.w - w) * 0.5, rect.y, w, rect.h]
    } else {
        let h = rect_aspect / map_aspect * rect.h;
        [rect.x, rect.y + (rect.h - h) * 0.5, rect.w, h]
    };
    let border = MAP_BORDER.min(w * 0.25).min(h * 0.25);
    x += border;
    y += border;
    w -= border * 2.0;
    h -= border * 2.0;
    [x, y, w, h]
}

fn world_to_map(compass: &DrawableCompass, map: [f32; 4], world: [f32; 2]) -> [f32; 2] {
    let b = compass.bounds;
    let d = [world[0] - b.upper_left[0], world[1] - b.upper_left[1]];
    let east = b.north[1] * d[0] - b.north[0] * d[1];
    let south = -b.north[1] * d[1] - b.north[0] * d[0];
    [
        map[0] + map[2] * (east / b.world_size[0]),
        map[1] + map[3] * (south / b.world_size[1]),
    ]
}

fn pic(
    args: &OwnerDrawArgs<'_>,
    rect: [f32; 4],
    st: [f32; 4],
    material: &str,
    namespace: asset_core::FamilyId,
    color: [f32; 4],
) -> Draw2dCmd {
    let applied = args.surface.apply_rect(
        rect[0],
        rect[1],
        rect[2],
        rect[3],
        args.rect.horz_align as i32,
        args.rect.vert_align as i32,
    );
    Draw2dCmd {
        x: applied.x,
        y: applied.y,
        w: applied.w,
        h: applied.h,
        s0: st[0],
        t0: st[1],
        s1: st[2],
        t1: st[3],
        color,
        material: material.to_owned(),
        material_namespace: namespace,
        op: Draw2dOp::StretchPic,
        provenance: Draw2dProvenance::OwnerDraw(args.item.owner_draw),
        layer: 1,
    }
}

/// Positive `deg` turns the picture clockwise on screen.
fn rotated_pic(
    args: &OwnerDrawArgs<'_>,
    center: [f32; 2],
    size: f32,
    deg: f32,
    material: &str,
    color: [f32; 4],
) -> Draw2dQuad {
    let (sin, cos) = deg.to_radians().sin_cos();
    let xy = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]].map(|p: [f32; 2]| {
        let x = p[0] * size;
        let y = p[1] * size;
        let r = args.surface.apply_rect(
            center[0] + x * cos - y * sin,
            center[1] + x * sin + y * cos,
            0.0,
            0.0,
            args.rect.horz_align as i32,
            args.rect.vert_align as i32,
        );
        [r.x, r.y]
    });
    Draw2dQuad {
        xy,
        st: [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        color,
        material: material.to_owned(),
        material_namespace: HUD_CHROME_NAMESPACE,
        provenance: Draw2dProvenance::OwnerDraw(args.item.owner_draw),
        layer: 1,
        clip: None,
        vector_glyph: None,
    }
}

fn selector_rect(map: [f32; 4], at: [f32; 2], fraction: f32) -> Option<([f32; 4], [f32; 4])> {
    let side = fraction * map[3];
    if side <= 0.0 {
        return None;
    }
    let center = [map[0] + map[2] * at[0], map[1] + map[3] * at[1]];
    let lo = [center[0] - side * 0.5, center[1] - side * 0.5];
    let x0 = lo[0].max(map[0]);
    let y0 = lo[1].max(map[1]);
    let x1 = (lo[0] + side).min(map[0] + map[2]);
    let y1 = (lo[1] + side).min(map[1] + map[3]);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some((
        [x0, y0, x1 - x0, y1 - y0],
        [
            (x0 - lo[0]) / side,
            (y0 - lo[1]) / side,
            (x1 - lo[0]) / side,
            (y1 - lo[1]) / side,
        ],
    ))
}

struct Scene<'a> {
    compass: &'a DrawableCompass,
    map_namespace: asset_core::FamilyId,
    selection: &'a sim::LocationSelection,
    cursor: LocationCursor,
    origin: [f32; 2],
    view_yaw: f32,
}

fn owner_draw(
    scene: &Scene<'_>,
    rotated: &mut Vec<Draw2dQuad>,
    args: OwnerDrawArgs<'_>,
    frame: &mut ChromeFrame,
) -> OwnerDrawPaint {
    let owner = args.item.owner_draw;
    if OWNER_DRAW_UNITS.contains(&owner) || args.rect.w <= 0.0 || args.rect.h <= 0.0 {
        return OwnerDrawPaint::Painted;
    }
    let map = full_map_rect(&args.rect, scene.compass.bounds.world_size);
    match owner {
        OWNER_DRAW_MAP => frame.list.cmds.push(pic(
            &args,
            map,
            [0.0, 0.0, 1.0, 1.0],
            &scene.compass.image_name,
            scene.map_namespace,
            args.color,
        )),
        OWNER_DRAW_PLAYER => {
            let at = world_to_map(scene.compass, map, scene.origin);
            rotated.push(rotated_pic(
                &args,
                at,
                PLAYER_SIZE,
                scene.compass.north_yaw - scene.view_yaw,
                &args.item.background,
                args.color,
            ));
        }
        OWNER_DRAW_SELECTOR => {
            let radius = scene.selection.radius;
            let fraction = if radius > 0.0 {
                (radius / scene.compass.bounds.world_size[1]).clamp(0.0, 1.0)
            } else {
                DEFAULT_RADIUS_FRACTION
            };
            if let Some((rect, st)) = selector_rect(map, scene.cursor.at, fraction) {
                frame.list.cmds.push(pic(
                    &args,
                    rect,
                    st,
                    &scene.selection.material,
                    HUD_CHROME_NAMESPACE,
                    args.color,
                ));
            }
            if scene.selection.choose_direction {
                for point in [scene.cursor.at, scene.cursor.aim] {
                    let center = [map[0] + map[2] * point[0], map[1] + map[3] * point[1]];
                    rotated.push(rotated_pic(
                        &args,
                        center,
                        ARROW_SIZE,
                        -scene.cursor.yaw,
                        ARROW_MATERIAL,
                        args.color,
                    ));
                    if scene.cursor.aim == scene.cursor.at {
                        break;
                    }
                }
            }
        }
        _ => {}
    }
    OwnerDrawPaint::Painted
}

pub(crate) fn update_targetmap(
    frame: &frame::FrameState,
    scene: &render_frontend::scene::RenderSceneState,
    net: &net::NetState,
    hud: &mut crate::HudState,
    assets: crate::HudAssets<'_>,
) {
    hud.pass.targetmap = TessJob::Hide;
    let presentation = net.local_presentation();
    if !hud.surface.is_ready() || frame.view_subject.in_killcam() {
        return;
    }
    let Some(snapshot) = presentation.snapshot() else {
        return;
    };
    let client = presentation.client_id();
    let Some(selection) = snapshot
        .meta
        .for_client(client)
        .and_then(|meta| meta.location_selection.as_ref())
    else {
        return;
    };
    let Some(ps) = presentation.player() else {
        return;
    };
    let Some(catalog) = assets.frontend.map(|content| &content.menus) else {
        diag::warn_once!(Ui, "MenuCatalog is not loaded; Font_s cannot be walked");
        return;
    };
    let Some(menu) = catalog.get(MENU) else {
        return;
    };
    let Some(drawable) = crate::compass::resolve(
        assets.compass.and_then(|c| c.at(ps.origin)),
        &mut hud.images,
    ) else {
        return;
    };
    let localize = assets.session.map(|state| &state.strings.0);
    let host = HudExprContext {
        menu: Some(menu),
        ms: milliseconds() as i32,
        selecting_location: true,
        selecting_direction: net.location_cursor.directing,
        radar_jam_intensity: Some(0.0),
        dvars: snapshot.meta.script_dvars(client),
        kind: Some(snapshot.meta.kind),
        localize,
        time_left: Some(0),
        rank_scores: RankScores::Zero,
        ..Default::default()
    };
    let draw_scene = Scene {
        compass: &drawable,
        map_namespace: drawable.namespace,
        selection,
        cursor: net.location_cursor,
        origin: [ps.origin[0], ps.origin[1]],
        view_yaw: ps.viewangles[1],
    };
    let mut rotated = Vec::new();
    let chrome = {
        let mut hook = |args: OwnerDrawArgs<'_>, frame: &mut ChromeFrame| {
            owner_draw(&draw_scene, &mut rotated, args, frame)
        };
        ChromeMenuPainter::new(
            menu,
            &host,
            &hud.surface,
            ChromeAssets {
                catalog: Some(catalog),
                localize,
            },
            ChromeMenuAnim::IDENTITY,
            &mut hud.expr_cache,
        )
        .paint(
            MenuVisOnError::HideAll,
            Some(&mut hook),
            ChromeMenuOverrides {
                skip: Some(&|item| item.background.to_ascii_lowercase().contains("stencil")),
                ..Default::default()
            },
        )
    };
    let gpu = HudGpuAccess::from_scene(scene);
    for cmd in &chrome.list.cmds {
        let _ = hud
            .images
            .get_native(cmd.material_namespace, &cmd.material, &gpu);
    }
    for quad in &rotated {
        let _ = hud
            .images
            .get_native(quad.material_namespace, &quad.material, &gpu);
    }
    let mut quads = tessellate_with_catalog(&chrome.list, Some(catalog));
    quads.extend(rotated);
    if !quads.is_empty() {
        hud.pass.targetmap = TessJob::Quads(quads);
    }
}
