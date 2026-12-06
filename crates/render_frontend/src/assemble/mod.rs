pub mod drawsurf;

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
    let mut casters = std::mem::take(&mut frontend.sun_shadow_caster_plan);
    let mut staged = std::mem::take(&mut frontend.static_sun_casters);
    let mut sun_staging = std::mem::take(&mut frontend.sun_shadow_staging);
    let tx = {
        let frontend_ro = &*frontend;
        let scene_ro = &*scene;
        let mut tx = None;
        frame::workers::compute_pool().in_place_scope(|scope| {
            scope.spawn(|_| {
                drawsurf::bake_static_sun_shadow_casters_into(
                    frontend_ro,
                    &mut casters,
                    &mut staged,
                    &mut sun_staging,
                );
            });
            tx = Some(crate::adapters::fx::system::generate_fx_transaction(
                scene_ro,
                anim,
                fx,
                frontend_ro,
                assets,
            ));
        });
        tx.expect("fx transaction generated")
    };
    frontend.sun_shadow_caster_plan = casters;
    frontend.static_sun_casters = staged;
    frontend.sun_shadow_staging = sun_staging;
    crate::adapters::fx::system::finish_fx_transaction(tx, scene, net, audio, anim, fx, frontend);
}

pub fn rebuild_draw_lanes(
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &render_anim::RenderAnimState,
    fx: &render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    scene: &render_scene::RenderSceneState,
) {
    let mut xmodel = std::mem::take(&mut frontend.xmodel_draw_plan);
    let mut xmodel_lane = std::mem::take(&mut frontend.xmodel_draw_lane);
    let mut fx_lane = std::mem::take(&mut frontend.fx_draw_lane);
    let mut static_lane = std::mem::take(&mut frontend.static_draw_lane);
    {
        let frontend_ro = &*frontend;
        frame::workers::compute_pool().in_place_scope(|scope| {
            scope.spawn(|_| {
                drawsurf::rebuild_static_draw_lane_into(frontend_ro, &mut static_lane, scene);
            });
            scope.spawn(|_| {
                drawsurf::rebuild_fx_draw_lane_into(fx, frontend_ro, &mut fx_lane, scene);
            });
            drawsurf::rebuild_xmodel_draw_lane_into(
                frame,
                net,
                anim,
                fx,
                frontend_ro,
                &mut xmodel,
                &mut xmodel_lane,
                scene,
            );
        });
    }
    frontend.xmodel_draw_plan = xmodel;
    frontend.xmodel_draw_lane = xmodel_lane;
    frontend.fx_draw_lane = fx_lane;
    frontend.static_draw_lane = static_lane;
}

pub use render_frame::packing::{
    HOST_XMODEL_RIGID_TESS_INFO_PACKED_ARM, PackDraw, PackKind, pack_spot_shadow_frontend,
    pack_sun_shadow_frontend,
};
