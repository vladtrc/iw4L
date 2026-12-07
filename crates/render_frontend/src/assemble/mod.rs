pub mod drawsurf;

pub fn prepare_static_sun_and_fx(
    scene: &mut crate::scene::RenderSceneState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let _prepare = perf::span!("static_sun_fx", "iw4l.render");
    frontend.model_lod_publication.prepare(
        frontend.world_scene.as_ref().map_or(0, |scene| scene.products_id),
        frontend.material_generation.catalog.generation_id().get(),
        frontend.smodel_gpu_plan.as_ref(),
        &frontend.lod_ramp_dvar.args(),
    );
    let mut casters = std::mem::take(&mut frontend.sun_shadow_caster_plan);
    let mut staged = std::mem::take(&mut frontend.static_sun_casters);
    let mut sun_staging = std::mem::take(&mut frontend.sun_shadow_staging);
    // `rebuild_static_draw_lane_into` only reads world/smodel/DPVS/camera state,
    // which is already finalized before FX runs. Overlapping it with `static_sun`
    // and `fx_present` hides `post_rebuild` behind FX generation on multi-core CPUs.
    let mut static_lane = std::mem::take(&mut frontend.static_draw_lane);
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
            scope.spawn(|_| {
                drawsurf::rebuild_static_draw_lane_into(frontend_ro, &mut static_lane, scene_ro);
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
    frontend.static_draw_lane = static_lane;
    crate::adapters::fx::system::finish_fx_transaction(tx, scene, net, audio, anim, fx, frontend);
}

pub fn rebuild_draw_lanes(
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    scene: &crate::scene::RenderSceneState,
) {
    let mut xmodel = std::mem::take(&mut frontend.xmodel_draw_plan);
    let mut xmodel_lane = std::mem::take(&mut frontend.xmodel_draw_lane);
    let mut fx_lane = std::mem::take(&mut frontend.fx_draw_lane);
    {
        let frontend_ro = &*frontend;
        frame::workers::compute_pool().in_place_scope(|scope| {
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
}

pub use render_gpu::contracts::shadow_geometry::{
    build_shadow_geometry,
};
