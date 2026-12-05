//! Single explicit frame execution sequence for PreUpdate, FixedUpdate, and Update.
use bevy_ecs::prelude::World;

pub(crate) fn pre_update(world: &mut World, has_shell_common: bool) {
    net::schedule::pre_update_begin(world);
    session::plugin::pre_update_campaign_and_master(world);
    bots::pre_update_prepare_navigation(world);
    console::pre_update_gamepad(world);
    net::schedule::pre_update_arm_prediction(world);
    render_anim::pre_update_reset_remote_kits(world);
    console::pre_update_input(world);
    audio::pre_update_sound_bank(world);
    session::plugin::pre_update_session_transitions(world);
    if has_shell_common {
        crate::launch::step_shell_common(world);
    }
    net::schedule::pre_update_match_boundary(world);
    replay::pre_update_sync_theater(world);
    session::plugin::pre_update_match_apply_and_load(world);
    audio::pre_update_match_audio(world);
    replay::pre_update_pump_playback(world);
    ui::pre_update_menu_load(world);
    session::plugin::pre_update_stamp_loaded_zone(world);
    bots::pre_update_fill_and_add(world);
    net::schedule::pre_update_edge_1(world);
    bots::pre_update_boot_and_tp(world);
    render_fx::system::pre_update_clear_vehicle_fx(world);
    net::schedule::pre_update_receive(world);
    theater::pre_update_attach_editor(world);
    net::schedule::pre_update_signon(world);
    replay::pre_update_record_received_ticks(world);
}

pub(crate) fn fixed_update(world: &mut World) {
    net::schedule::fixed_begin_and_advance(world);
    bots::fixed_think(world);
    net::schedule::fixed_step_and_fanout(world);
    replay::fixed_record_server_tick(world);
    net::schedule::fixed_bookkeeping(world);
}

pub(crate) fn update(world: &mut World) {
    // Reconcile
    net::schedule::update_reconcile_begin(world);
    render_fx::system::update_latch_cgame_active(world);
    net::schedule::update_reconcile_events(world);
    render_fx::system::update_stamp_presentation_clock(world);

    // Input & Predict
    net::schedule::update_input(world);
    theater::update_select_player(world);
    net::schedule::update_edge_4(world);
    session::plugin::update_guard_local_input(world);
    net::schedule::update_predict(world);
    audio::update_predict_audio(world);
    net::schedule::update_send(world);

    // Present: wake, admission, physics, camera, HUD, FPV
    render_frontend::schedule::update_dyn_ent_wake_and_gpu(world);
    session::plugin::update_admission(world);
    render_anim::update_dyn_ent_phys(world);
    session::plugin::update_join_local_on_class_select(world);
    ui::update_class_availability(world);
    render_frontend::schedule::update_fly_camera_and_gaps(world);
    net::schedule::update_publish_presented(world);
    session::plugin::update_life_front_and_view_subject(world);
    render_anim::update_view_kick_and_screen_effects(world);
    hud::update_surfaces_and_primary(world);
    theater::update_camera_step(world);
    render_anim::update_sync_camera_from_presented(world);
    render_fx::system::update_stamp_fx_camera_origin(world);
    render_anim::update_fpv_spawn_tick_place(world);
    render_frontend::schedule::update_size_scene_ent_cell_bits(world);
    render_anim::update_fpv_stamp_and_skin(world);
    hud::update_secondary(world);
    render_anim::update_fpv_dobj_pose(world);
    ui::update_class_equip(world);
    session::plugin::update_arm_and_input_policy(world);

    // Present: world spawn, DPVS, scene occupancy, posing, FX, lighting, assemble
    render_frontend::schedule::update_spawn_world(world);
    render_anim::update_prepare_fpv_and_materials(world);
    render_frontend::schedule::update_fog_smodel_sky_plans(world);
    if frame::in_match(world) {
        world
            .run_system_cached(render_scene::host::clear_host_gfx_scene)
            .unwrap();
    }
    hud::update_connection_notice(world);
    render_anim::update_sync_fpv_held_weapon(world);
    session::plugin::update_follow_round(world);
    render_frontend::schedule::update_view_and_dpvs(world);
    render::update_acceptance(world);
    render_anim::update_sync_and_occupy_remote_and_script_models(world);
    render_frontend::schedule::update_enqueue_fpv_model_lighting(world);
    render_anim::update_occupy_missiles_and_items(world);
    render_frontend::schedule::update_log_dpvs_stats_once(world);
    render_anim::update_occupy_fpv_and_remote(world);
    render_frontend::schedule::update_gfx_scene_and_brushes(world);
    render_anim::update_begin_remote_body_tess(world);
    render_frontend::schedule::update_scene_ent_visibility(world);
    render_anim::update_pose_bodies_items_missiles(world);
    render_frontend::schedule::update_sun_shadow_frame(world);
    render_anim::update_pose_script_models(world);
    render::update_overhead_posed_players(world);
    render_frontend::schedule::update_fx_and_glass(world);
    if frame::in_match(world) {
        world
            .run_system_cached(render_scene::host::snapshot_spot_shadow_occupancy)
            .unwrap();
    }
    render_frontend::schedule::update_smodel_lighting_and_cache(world);
    render::update_overhead_posed_models(world);
    render_anim::update_publish_missile_poses(world);
    render_frontend::schedule::update_fx_remaining(world);
    render_anim::update_enqueue_remote_body_lighting(world);
    render_frontend::schedule::update_drain_cell_dyn_model_cmds(world);
    render_anim::update_dyn_ent_draw(world);
    render_frontend::schedule::update_ingest_and_model_lighting(world);
    render_anim::update_submit_remote_bodies(world);
    render_frontend::schedule::update_assemble_and_publish(world);
    hud::update_overhead_and_flush(world);
    net::schedule::update_edge_7(world);

    // Ui
    ui::update_gap_hud(world);
    hud::update_ui_open(world);
    ui::update_warm_class_select_icons(world);
    theater::update_ui(world);
    session::plugin::update_drive_class_select_screen(world);
    hud::update_ui_setup(world);
    ui::update_menu_stores(world);
    hud::update_ui_visibility(world);
    net::schedule::update_edge_8(world);

    // Effects
    audio::update_eq(world);
    render_fx::system::update_fx_effects(world);
    render_frontend::schedule::update_missile_present_state(world);
    audio::update_effects(world);
    frame::scope::capture_census(world);
    net::schedule::update_edge_9(world);

    // Diag
    console::update_dispatch_begin(world);
    session::plugin::update_sync_prediction_metrics(world);
    render_anim::update_sync_fpv_status_to_probe(world);
    console::update_dispatch_menus_and_diag(world);
    net::schedule::update_diag(world);
    theater::update_diag(world);
    console::update_dispatch_tail(world);
    net::schedule::update_edge_10(world);
}
