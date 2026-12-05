pub mod drawsurf;
pub mod pack;

pub fn prepare_static_sun_and_fx(
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let _prepare = perf::span!("static_sun_fx", "iw4l.render");
    drawsurf::bake_static_sun_shadow_casters(frontend);
    crate::adapters::fx::system::run_generate_and_commit_fx(
        scene, net, audio, anim, fx, frontend, assets,
    );
}

pub fn rebuild_draw_lanes(
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &render_anim::RenderAnimState,
    fx: &render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    scene: &render_scene::RenderSceneState,
) {
    drawsurf::rebuild_xmodel_draw_lane(frame, net, anim, fx, frontend, scene);
    drawsurf::rebuild_fx_draw_lane(fx, frontend, scene);
    drawsurf::rebuild_static_draw_lane(frontend, scene);
}
