pub fn update_dyn_ent_wake_and_gpu(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    if !frame.in_match() {
        return;
    }
    crate::adapters::anim::dyn_ent_wake::run_wake_player_overlap(scene, net, anim, frontend);
    crate::prepare::scene::world_gpu::consume_gpu_load_progress(frontend, scene);
    crate::adapters::anim::dyn_ent_wake::run_reconstruct_dyn_ent_presentation(
        scene, net, anim, frontend,
    );
    crate::adapters::anim::dyn_ent_brush::run_link_dyn_ent_brush_cells(scene, frontend);
    crate::adapters::anim::dyn_ent_wake::run_broadphase_and_pellets(
        scene, net, anim, fx, frontend, assets,
    );
}

pub fn update_fly_camera_and_gaps(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    crate::prepare::scene::camera::fly_camera(frame, net, scene);
    crate::prepare::scene::cull::log_script_model_gaps_once(frontend, scene);
}

pub fn update_size_scene_ent_cell_bits(
    frame: &frame::FrameState,
    frontend: &mut crate::RenderFrontendState,
) {
    if frame.in_match() {
        crate::adapters::anim::dyn_ent_brush::run_size_scene_ent_cell_bits(frontend);
    }
}

pub fn update_spawn_world(
    frame: &mut frame::FrameState,
    assets: crate::RenderFrontendAssets<'_>,
    net: &net::NetState,
    anim: &render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    if !frame.in_match() {
        return;
    }
    crate::prepare::scene::spawn::spawn_world(frame, assets, anim, fx, frontend, scene);
    crate::prepare::scene::model_lighting_cache::begin_dyn_model_lighting_frame(
        frontend, net, scene,
    );
    crate::prepare::scene::spawn::check_skin_support(assets, frontend, scene);
    crate::prepare::scene::world_gpu::publish_gpu_submit_demand(frontend);
    crate::assemble::drawsurf::tess::world::build_world_draw_gpu_plan(frontend);
    crate::prepare::scene::spawn::spawn_world_finish(frame, assets, fx, frontend, scene);
}

pub fn update_fog_smodel_sky_plans(
    frame: &frame::FrameState,
    net: &net::NetState,
    frontend: &mut crate::RenderFrontendState,
) {
    if frame.in_match() {
        crate::assemble::drawsurf::fog::sync_script_fog(frontend, net);
        crate::assemble::drawsurf::tess::smodel::build_smodel_gpu_plan(frontend);
    }
    crate::assemble::drawsurf::tess::sky::build_sky_model_draw_plan(frontend);
}

pub fn update_view_and_dpvs(
    frame: &frame::FrameState,
    assets: crate::RenderFrontendAssets<'_>,
    net: &net::NetState,
    anim: &render_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    crate::prepare::scene::view_parms::stamp_prepared_scene_view(frontend, net, scene);
    if frame.in_match() {
        crate::assemble::drawsurf::film_vision_view::run_film_vision_view(
            frame, net, frontend, scene,
        );
    }
    crate::assemble::drawsurf::water_sheeting::update_water_sheeting(frame, net, frontend, scene);
    if !frame.in_match() {
        return;
    }
    crate::assemble::drawsurf::dof::update_dof(frame, assets, net, anim, frontend, scene);
    crate::assemble::drawsurf::publish_sun_effects_frame(frontend, net, scene);
    crate::prepare::scene::sun_stage::update_active_sun_stage(frontend, scene);
    crate::prepare::scene::cull::apply_dpvs_cull(frame, net, frontend, scene);
    crate::prepare::scene::cell_frustum_cmds::enqueue_cell_frustum_cmds_after_vis(frontend);
}

pub fn update_enqueue_fpv_model_lighting(
    frame: &frame::FrameState,
    assets: crate::RenderFrontendAssets<'_>,
    anim: &render_anim::RenderAnimState,
    net: &net::NetState,
    scene: &mut render_scene::RenderSceneState,
) {
    if frame.in_match() {
        crate::prepare::scene::model_lighting_cache::enqueue_fpv_model_lighting(
            assets, anim, net, scene,
        );
    }
}

pub fn update_log_dpvs_stats_once(
    frame: &frame::FrameState,
    frontend: &mut crate::RenderFrontendState,
) {
    if frame.in_match() {
        crate::prepare::scene::cull::log_dpvs_stats_once(frontend);
    }
}

pub fn update_gfx_scene_and_brushes(
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &render_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    if !frame.in_match() {
        return;
    }
    crate::prepare::scene::gfx_scene::apply_anim_dobj_scene_submissions(anim, frontend, scene);
    crate::prepare::scene::gfx_scene::occupy_script_brush_scene(frontend, net, scene);
    crate::adapters::anim::dyn_ent_brush::run_exec_cell_dyn_brush_cmds(scene, frontend);
}

pub fn update_scene_ent_visibility(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    frontend: &mut crate::RenderFrontendState,
) {
    if frame.in_match() {
        crate::adapters::anim::dyn_ent_brush::run_scene_ent_visibility(scene, frontend);
    }
}

pub fn update_sun_shadow_frame(
    frame: &frame::FrameState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    if frame.in_match() {
        crate::assemble::drawsurf::publish_sun_shadow_frame(frontend, scene);
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit domain state references replace Bevy World."
)]
pub fn update_fx_and_glass(
    frame: &frame::FrameState,
    scene: &render_scene::RenderSceneState,
    net: &mut net::NetState,
    audio: &mut audio::AudioState,
    anim: &mut render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    if frame.in_match() {
        crate::adapters::fx::system::run_fx_and_glass_update(
            frame, scene, net, audio, anim, fx, frontend, assets,
        );
    }
}

pub fn update_smodel_lighting_and_cache(
    frame: &frame::FrameState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    if !frame.in_match() {
        return;
    }
    crate::prepare::scene::smodel_lighting::update_smodel_lighting(frontend, scene);
    crate::prepare::scene::smodel_geom_cache::cache_visible_smodel_surfaces(frontend, scene);
    crate::prepare::scene::smodel_geom_cache::skin_cached_static_model_cmd(frontend);
}

pub fn update_fx_remaining(
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
) {
    if frame.in_match() {
        crate::adapters::fx::system::run_tick_fx_remaining_update(net, anim, fx, frontend);
    }
}

pub fn update_drain_cell_dyn_model_cmds(
    frame: &frame::FrameState,
    frontend: &mut crate::RenderFrontendState,
) {
    if frame.in_match() {
        crate::adapters::anim::dyn_ent::run_drain_cell_dyn_model_cmds(frontend);
    }
}

pub fn update_ingest_and_model_lighting(
    frame: &frame::FrameState,
    frontend: &mut crate::RenderFrontendState,
    scene: &mut render_scene::RenderSceneState,
) {
    if !frame.in_match() {
        return;
    }
    crate::assemble::drawsurf::ingest_drawsurf_list(frontend);
    crate::prepare::scene::model_lighting_cache::update_dirty_model_lighting(frontend, scene);
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit domain state references replace Bevy World."
)]
pub fn update_assemble_and_publish(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &mut render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    if !frame.in_match() {
        return;
    }
    {
        let _s = perf::span!("assemble_pre_sun", "iw4l.render");
        crate::assemble::drawsurf::tess::xmodel::apply_resolved_xmodel_lighting(anim, scene);
        crate::assemble::drawsurf::tess::glass::enqueue_glass_model_lighting(frontend, scene);
        crate::prepare::scene::model_lighting_cache::update_glass_dyn_lighting(frontend, scene);
        crate::assemble::drawsurf::tess::glass::apply_glass_model_lighting(frontend, scene);
        crate::assemble::drawsurf::update_command_context_code_sources(frontend, net, scene);
    }
    crate::assemble::prepare_static_sun_and_fx(scene, net, audio, anim, fx, frontend, assets);
    {
        let _s = perf::span!("assemble_open_fx_light", "iw4l.render");
        crate::assemble::drawsurf::open_frame_products(fx, frontend, scene);
        crate::prepare::scene::model_lighting_cache::update_fx_dyn_lighting(frontend, scene);
        crate::assemble::drawsurf::tess::xmodel::apply_resolved_fx_model_lighting(fx, scene);
    }
    {
        let _s = perf::span!("assemble_rebuild_lanes", "iw4l.render");
        crate::assemble::rebuild_draw_lanes(frame, net, anim, fx, frontend, scene);
    }
    {
        let _s = perf::span!("assemble_spot_shadow", "iw4l.render");
        crate::assemble::drawsurf::bake_spot_shadow_casters(frontend, scene);
        crate::assemble::drawsurf::execute_spot_product(frontend);
    }
    {
        let _s = perf::span!("assemble_sun_shadow", "iw4l.render");
        crate::assemble::drawsurf::bake_sun_shadow_casters(frontend);
        crate::assemble::drawsurf::execute_sun_product(frontend);
    }
    crate::assemble::drawsurf::execute_camera_products(frontend, scene);
    {
        let _s = perf::span!("assemble_publish", "iw4l.render");
        crate::assemble::drawsurf::publish_frame_products(anim, frontend, scene);
    }
}

pub fn update_missile_present_state(
    frame: &frame::FrameState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &mut render_anim::RenderAnimState,
    fx: &mut render_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    if frame.in_match() {
        crate::adapters::fx::system::run_tick_missile_present_state(
            net, audio, anim, fx, frontend, assets,
        );
    }
}
