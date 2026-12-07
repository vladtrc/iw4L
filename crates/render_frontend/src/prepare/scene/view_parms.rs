use render_gpu::resources::colour::Rgba;
use crate::scene::camera_state::{ClearColorConfig, Projection, Viewport};
pub use crate::scene::{
    LockPvsView, PortalRenderControls, PreparedSceneView, RLockPvs, RSubwindowDvar,
    RZnearDepthhackDvar, RZnearDvar, SceneViewProjection, SceneViewTarget, SmEnableDvar,
    SmSunEnableDvar, host_clip_from_view, lens_world_from_parent_child, pack_live_view_parms,
    prepare_scene_view,
};

use glam::prelude::*;

struct SceneViewFog<'w> {
    dvars: &'w crate::assemble::drawsurf::fog::FogDvars,
    map_fog: Option<&'w crate::assemble::drawsurf::MapFrameFog>,
    clock: &'w net::FrameClock,
}

impl SceneViewFog<'_> {
    fn clear_color(&self) -> ClearColorConfig {
        match self.map_fog.map(|f| f.sample(self.clock.time())) {
            Some(f) if self.dvars.zfar > 0.0 && f.density() != 0.0 => {
                let rgb = f
                    .color_rgb
                    .map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5).floor() / 255.0);
                ClearColorConfig::Custom(Rgba::linear_rgba(rgb[0], rgb[1], rgb[2], 1.0))
            }
            _ => ClearColorConfig::Default,
        }
    }

    fn far_plane(&self, fallback: f32) -> f32 {
        if self.dvars.zfar > 0.0 {
            self.dvars.zfar
        } else {
            fallback
        }
    }
}

pub fn stamp_prepared_scene_view(
    frontend: &mut crate::RenderFrontendState,
    net: &net::NetState,
    scene_state: &mut crate::scene::RenderSceneState,
) {
    let fog = SceneViewFog {
        dvars: &frontend.fog_dvars,
        map_fog: frontend.map_frame_fog.as_ref(),
        clock: &net.frame_clock,
    };
    let znear = &scene_state.r_znear;
    let depthhack = &scene_state.r_znear_depthhack;
    let subwindow = &scene_state.r_subwindow;
    let view = &mut scene_state.prepared_scene_view;
    let lock_pvs = &mut scene_state.r_lock_pvs;
    let scene_cam = &mut scene_state.active_camera;

    *view = PreparedSceneView::default();
    let Some(cam) = scene_cam.get_mut() else {
        return;
    };
    let parent = &cam.host_pose;
    let camera_world = &cam.world;
    let child = &cam.lens_pose;
    let projection = &cam.projection;
    let camera = &mut cam.camera;
    let Projection(crate::scene::camera_state::ProjectionState::Perspective(persp)) = projection
    else {
        return;
    };
    let mut aspect = persp.aspect_ratio;
    if aspect < 1e-3
        && let Some(vw) = camera.logical_viewport_size()
        && vw.y > 0.0
    {
        aspect = vw.x / vw.y;
    }
    if aspect < 1e-3 {
        aspect = 16.0 / 9.0;
    }
    let (rt_w, rt_h) = camera
        .physical_target_size()
        .and_then(|rt| i32::try_from(rt.x).ok().zip(i32::try_from(rt.y).ok()))
        .unwrap_or((0, 0));
    let scene_viewport = hud_iw4::subwindow_to_viewport(
        subwindow.left,
        subwindow.right,
        subwindow.top,
        subwindow.bottom,
        rt_w,
        rt_h,
    );
    if hud_iw4::subwindow_is_full(
        subwindow.left,
        subwindow.right,
        subwindow.top,
        subwindow.bottom,
    ) || scene_viewport.width <= 0
        || scene_viewport.height <= 0
        || scene_viewport.x < 0
        || scene_viewport.y < 0
    {
        camera.viewport = None;
    } else {
        camera.viewport = Some(Viewport {
            physical_position: UVec2::new(scene_viewport.x as u32, scene_viewport.y as u32),
            physical_size: UVec2::new(
                scene_viewport.width as u32,
                scene_viewport.height as u32,
            ),
            depth: 0.0..1.0,
        });
    }

    camera.clear_color = fog.clear_color();
    let dpvs_z_near = hud_iw4::znear_from_refdef(0.0, znear.value);
    *view = prepare_scene_view(
        lens_world_from_parent_child(*parent, *child),
        SceneViewProjection {
            fov: persp.fov,
            aspect,
            near: persp.near,
            far: fog.far_plane(persp.far),
            dpvs_z_near,
            depth_hack_near: depthhack.value,
        },
        SceneViewTarget {
            width: rt_w,
            height: rt_h,
            viewport: scene_viewport,
        },
    );
    view.physical_world = camera_world.0;
    lock_pvs.apply_after_stamp(view);

    crate::prepare::scene::lod_settings::update_lod_parms(
        view.tan_half_fov_y(),
        &mut frontend.lod_ramp_dvar,
        &mut scene_state.lod_ramp_skinned_dvar,
    );
}
