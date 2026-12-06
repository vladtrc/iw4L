//! Single explicit frame execution sequence for PreUpdate, FixedUpdate, and Update.
use crate::engine_state::EngineState;

macro_rules! console_deps {
    ($s:expr) => {
        console::ConsoleDeps {
            frame: &mut $s.frame,
            net: &mut $s.net,
            bots: &mut $s.bots,
            audio: &mut $s.audio,
            hud: &mut $s.hud,
            scene: &mut $s.scene,
            anim: &mut $s.anim,
            fx: &mut $s.fx,
            frontend: &mut $s.frontend,
            session: &mut $s.session,
            render: &mut $s.render,
            ui: &mut $s.ui,
            replay: &mut $s.replay,
        }
    };
}

pub(crate) fn pre_update(s: &mut EngineState, has_shell_common: bool) {
    net::schedule::pre_update_begin(&s.frame, &mut s.net);
    session::plugin::pre_update_campaign_and_master(&mut s.frame, &mut s.net, &mut s.session);
    bots::pre_update_prepare_navigation(
        &mut s.frame,
        &s.net,
        &mut s.bots,
        Some(&s.session.load_runtime),
    );
    console::pre_update_gamepad(&mut s.console, &mut s.frame, &s.hud);
    net::schedule::pre_update_arm_prediction(&s.frame, &mut s.net);
    {
        let assets = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::pre_update_reset_remote_kits(&s.frame, &mut s.anim, assets);
    }
    {
        let mut deps = console_deps!(s);
        console::pre_update_input(&mut s.console, &mut deps);
    }
    audio::pre_update_sound_bank(
        &s.frame,
        &mut s.audio,
        Some(&s.session.load_runtime),
        &mut s.session.prepared_match_sound,
    );
    session::plugin::pre_update_session_transitions(&mut s.frame, &mut s.net, &mut s.session);
    if has_shell_common {
        crate::launch::step_shell_common(s);
    }
    net::schedule::pre_update_match_boundary(&mut s.frame, &mut s.net);
    replay::pre_update_sync_theater(&mut s.frame, &s.session, &mut s.replay);
    session::plugin::pre_update_match_apply_and_load(
        &mut s.frame,
        &s.net,
        &s.audio,
        &s.scene.sim_camera,
        &mut s.session,
    );
    audio::pre_update_match_audio(
        &s.frame,
        &mut s.audio,
        s.session.prepared_weapons.as_ref().map(|w| w.get()),
        s.session.type10_sound_hints.as_ref(),
        s.session.frontend_content.as_ref(),
        s.session.session_presentation.as_ref(),
        Some(&s.session.load_runtime),
    );
    replay::pre_update_pump_playback(&s.frame, &mut s.net, &mut s.replay);
    ui::pre_update_menu_load(&mut s.frame, &mut s.scene, &mut s.session, &mut s.ui);
    session::plugin::pre_update_stamp_loaded_zone(&mut s.frame, &mut s.session);
    bots::pre_update_fill_and_add(&s.frame, &s.net, &mut s.bots);
    net::schedule::pre_update_edge_1(&s.frame);
    bots::pre_update_boot_and_tp(&s.frame, &mut s.net, &mut s.bots);
    render_fx::system::pre_update_clear_vehicle_fx(&s.frame, &mut s.fx);
    net::schedule::pre_update_receive(&s.frame, &mut s.net);
    theater::pre_update_attach_editor(&mut s.theater, &mut s.replay);
    net::schedule::pre_update_signon(&mut s.frame, &mut s.net);
    replay::pre_update_record_received_ticks(&s.frame, &s.net, &mut s.replay);
}

pub(crate) fn fixed_update(s: &mut EngineState) {
    net::schedule::fixed_begin_and_advance(&s.frame, &mut s.net);
    bots::fixed_think(&s.frame, &mut s.net, &mut s.bots);
    net::schedule::fixed_step_and_fanout(&mut s.frame, &mut s.net);
    replay::fixed_record_server_tick(&s.frame, &s.net, &mut s.replay);
    net::schedule::fixed_bookkeeping(&s.frame, &mut s.net);
}

pub(crate) fn update(s: &mut EngineState) {
    // Reconcile
    net::schedule::update_reconcile_begin(&s.frame, &mut s.net);
    render_fx::system::update_latch_cgame_active(&s.frame, &s.scene, &mut s.net);
    net::schedule::update_reconcile_events(&s.frame, &mut s.net);
    s.flush_net_entity_events();
    render_fx::system::update_stamp_presentation_clock(&s.frame, &s.net, &mut s.fx);

    // Input & Predict
    net::schedule::update_input(&s.frame, &mut s.net);
    theater::update_select_player(
        &s.theater,
        &mut s.frame,
        &mut s.net,
        &mut s.scene,
        &s.replay,
    );
    net::schedule::update_edge_4(&s.frame);
    session::plugin::update_guard_local_input(&s.frame, &mut s.net, &s.session);
    net::schedule::update_predict(&s.frame, &mut s.net);
    s.flush_net_entity_events();
    audio::update_predict_audio(&s.frame, &s.net, &mut s.audio);
    net::schedule::update_send(&s.frame, &mut s.net);

    // Present: wake, admission, physics, camera, HUD, FPV
    {
        let _s = perf::span!("present_dyn_ent_phys", "iw4l.frame");
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_dyn_ent_wake_and_gpu(
            &s.frame,
            &mut s.scene,
            &s.net,
            &mut s.anim,
            &mut s.fx,
            &mut s.frontend,
            fa,
        );
        session::plugin::update_admission(
            &mut s.frame,
            &mut s.net,
            &s.audio,
            &s.frontend,
            &mut s.session,
        );
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_dyn_ent_phys(&s.frame, &mut s.scene, &s.net, &mut s.anim, aa);
    }
    session::plugin::update_join_local_on_class_select(&s.frame, &mut s.net, &mut s.session);
    ui::update_class_availability(&mut s.frame, &s.net, &s.session, &mut s.ui);
    render_frontend::schedule::update_fly_camera_and_gaps(
        &mut s.frame,
        &s.net,
        &mut s.frontend,
        &mut s.scene,
    );
    net::schedule::update_publish_presented(&s.frame, &mut s.net);
    session::plugin::update_life_front_and_view_subject(&mut s.frame, &s.net, &mut s.session);
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_view_kick_and_screen_effects(
            &mut s.frame,
            &s.net,
            &mut s.anim,
            aa,
        );
    }
    {
        let _s = perf::span!("present_hud_primary", "iw4l.frame");
        let ha = hud::HudAssets {
            frontend: s.session.frontend_content.as_ref(),
            session: s.session.session_presentation.as_ref(),
            weapons: s.session.prepared_weapons.as_ref().map(|w| w.get()),
            compass: s.session.session_compass.as_ref(),
            ui_images: s.session.active_ui_images.as_ref(),
            player_data: Some(s.session.local_player_data.get()),
        };
        hud::update_surfaces_and_primary(&mut s.frame, &s.scene, &mut s.net, &mut s.hud, ha);
    }
    theater::update_camera_step(
        &mut s.theater,
        &s.frame,
        &mut s.net,
        &mut s.scene,
        &s.anim,
        &s.replay,
        &s.console,
    );
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_sync_camera_from_presented(
            &mut s.frame,
            &mut s.scene,
            &mut s.net,
            &mut s.anim,
            aa,
        );
    }
    render_fx::system::update_stamp_fx_camera_origin(&s.frame, &s.scene, &mut s.fx);
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_fpv_spawn_tick_place(
            &s.frame,
            &mut s.scene,
            &mut s.net,
            &mut s.anim,
            aa,
        );
    }
    render_frontend::schedule::update_size_scene_ent_cell_bits(&s.frame, &mut s.frontend);
    {
        let _s = perf::span!("present_fpv_early", "iw4l.frame");
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_fpv_stamp_and_skin(
            &s.frame,
            &mut s.scene,
            &mut s.audio,
            &mut s.anim,
            aa,
        );
    }
    {
        let _s = perf::span!("present_hud_secondary", "iw4l.frame");
        let ha = hud::HudAssets {
            frontend: s.session.frontend_content.as_ref(),
            session: s.session.session_presentation.as_ref(),
            weapons: s.session.prepared_weapons.as_ref().map(|w| w.get()),
            compass: s.session.session_compass.as_ref(),
            ui_images: s.session.active_ui_images.as_ref(),
            player_data: Some(s.session.local_player_data.get()),
        };
        hud::update_secondary(&mut s.frame, &s.scene, &mut s.net, &mut s.hud, ha);
    }
    render_anim::update_fpv_dobj_pose(&s.frame, &mut s.anim);
    ui::update_class_equip(&s.frame, &mut s.net, &s.session, &mut s.ui);
    session::plugin::update_arm_and_input_policy(
        &mut s.frame,
        &mut s.net,
        &s.session,
        &mut s.scene.sim_camera,
    );

    // Present: world spawn, DPVS, scene occupancy, posing, FX, lighting, assemble
    {
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_spawn_world(
            &mut s.frame,
            fa,
            &s.net,
            &s.anim,
            &mut s.fx,
            &mut s.frontend,
            &mut s.scene,
        );
    }
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_prepare_fpv_and_materials(&s.frame, &s.scene, &s.net, &mut s.anim, aa);
    }
    render_frontend::schedule::update_fog_smodel_sky_plans(&s.frame, &s.net, &mut s.frontend);
    if s.frame.in_match() {
        render_scene::host::clear_host_gfx_scene(
            &mut s.scene.host_gfx_scene,
            &mut s.scene.scene_ent_skin_inputs,
            &mut s.scene.spot_shadow_occupancy,
        );
    }
    {
        let ha = hud::HudAssets {
            frontend: s.session.frontend_content.as_ref(),
            session: s.session.session_presentation.as_ref(),
            weapons: s.session.prepared_weapons.as_ref().map(|w| w.get()),
            compass: s.session.session_compass.as_ref(),
            ui_images: s.session.active_ui_images.as_ref(),
            player_data: Some(s.session.local_player_data.get()),
        };
        hud::update_connection_notice(&s.frame, &s.scene, &mut s.net, &mut s.hud, ha);
    }
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_sync_fpv_held_weapon(&mut s.frame, &s.scene, &s.net, &mut s.anim, aa);
    }
    session::plugin::update_follow_round(&s.frame, &s.net, &mut s.session);
    {
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_view_and_dpvs(
            &s.frame,
            fa,
            &s.net,
            &s.anim,
            &mut s.frontend,
            &mut s.scene,
        );
    }
    render::update_acceptance(&s.frame, &mut s.scene, &s.frontend, &mut s.render);
    {
        let _s = perf::span!("present_occupy_remote_script", "iw4l.frame");
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_sync_and_occupy_remote_and_script_models(
            &s.frame,
            &mut s.scene,
            &s.net,
            &mut s.anim,
            aa,
        );
    }
    {
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_enqueue_fpv_model_lighting(
            &s.frame,
            fa,
            &s.anim,
            &s.net,
            &mut s.scene,
        );
    }
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_occupy_missiles_and_items(&s.frame, &s.scene, &s.net, &mut s.anim, aa);
    }
    render_frontend::schedule::update_log_dpvs_stats_once(&s.frame, &mut s.frontend);
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_occupy_fpv_and_remote(&s.frame, &s.scene, &s.net, &mut s.anim, aa);
    }
    {
        let _s = perf::span!("present_gfx_and_vis", "iw4l.frame");
        render_frontend::schedule::update_gfx_scene_and_brushes(
            &s.frame,
            &s.net,
            &s.anim,
            &mut s.frontend,
            &mut s.scene,
        );
        render_anim::update_begin_remote_body_tess(&s.frame);
        render_frontend::schedule::update_scene_ent_visibility(
            &s.frame,
            &mut s.scene,
            &mut s.frontend,
        );
    }
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_pose_bodies_items_missiles(
            &s.frame,
            &mut s.scene,
            &s.net,
            &mut s.anim,
            aa,
        );
    }
    render_frontend::schedule::update_sun_shadow_frame(&s.frame, &mut s.frontend, &mut s.scene);
    {
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_pose_script_models(&s.frame, &mut s.scene, &s.net, &mut s.anim, aa);
    }
    render::update_overhead_posed_players(&s.frame, &s.anim, &s.net, &mut s.hud);
    {
        let _s = perf::span!("present_fx_and_glass", "iw4l.frame");
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_fx_and_glass(
            &s.frame,
            &s.scene,
            &mut s.net,
            &mut s.audio,
            &mut s.anim,
            &mut s.fx,
            &mut s.frontend,
            fa,
        );
    }
    if s.frame.in_match() {
        render_scene::host::snapshot_spot_shadow_occupancy(
            &s.scene.host_gfx_scene,
            &mut s.scene.spot_shadow_occupancy,
            &mut s.scene.spot_shadow_origin_track,
        );
    }
    {
        let _s = perf::span!("present_smodel_lighting", "iw4l.frame");
        render_frontend::schedule::update_smodel_lighting_and_cache(
            &s.frame,
            &mut s.frontend,
            &mut s.scene,
        );
    }
    render::update_overhead_posed_models(&s.frame, &s.anim, &mut s.hud);
    render_anim::update_publish_missile_poses(&s.frame, &mut s.anim);
    {
        let _s = perf::span!("present_fx_rem_and_dyn_draw", "iw4l.frame");
        render_frontend::schedule::update_fx_remaining(
            &s.frame,
            &s.net,
            &s.anim,
            &mut s.fx,
            &s.frontend,
        );
        render_anim::update_enqueue_remote_body_lighting(&s.frame, &mut s.scene, &mut s.anim);
        render_frontend::schedule::update_drain_cell_dyn_model_cmds(&s.frame, &mut s.frontend);
        let aa = render_anim::RenderAnimAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            scene_models: s.frontend.prepared_scene_models.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_anim::update_dyn_ent_draw(&s.frame, &mut s.scene, &mut s.anim, aa);
    }
    {
        let _s = perf::span!("present_ingest_lighting", "iw4l.frame");
        render_frontend::schedule::update_ingest_and_model_lighting(
            &s.frame,
            &mut s.frontend,
            &mut s.scene,
        );
    }
    {
        let _s = perf::span!("present_submit_remote_bodies", "iw4l.frame");
        render_anim::update_submit_remote_bodies(&s.frame, &s.scene, &mut s.anim);
    }
    {
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_assemble_and_publish(
            &s.frame,
            &mut s.scene,
            &s.net,
            &mut s.audio,
            &mut s.anim,
            &mut s.fx,
            &mut s.frontend,
            fa,
        );
    }
    {
        let _s = perf::span!("present_hud_flush", "iw4l.frame");
        let ha = hud::HudAssets {
            frontend: s.session.frontend_content.as_ref(),
            session: s.session.session_presentation.as_ref(),
            weapons: s.session.prepared_weapons.as_ref().map(|w| w.get()),
            compass: s.session.session_compass.as_ref(),
            ui_images: s.session.active_ui_images.as_ref(),
            player_data: Some(s.session.local_player_data.get()),
        };
        hud::update_overhead_and_flush(&s.frame, &s.scene, &mut s.net, &mut s.hud, ha);
    }
    net::schedule::update_edge_7(&s.frame);

    // Ui
    let _ui_span = perf::span!("update_ui", "iw4l.frame");
    ui::update_gap_hud(&s.frame, &s.session, &mut s.ui);
    {
        let ha = hud::HudAssets {
            frontend: s.session.frontend_content.as_ref(),
            session: s.session.session_presentation.as_ref(),
            weapons: s.session.prepared_weapons.as_ref().map(|w| w.get()),
            compass: s.session.session_compass.as_ref(),
            ui_images: s.session.active_ui_images.as_ref(),
            player_data: Some(s.session.local_player_data.get()),
        };
        hud::update_ui_open(&s.frame, &mut s.hud, ha);
    }
    ui::update_warm_class_select_icons(&s.scene, &s.session, &mut s.ui);
    theater::update_ui(
        &mut s.theater,
        &mut s.frame,
        &s.scene,
        &s.replay,
        &mut s.ui,
        &s.console,
    );
    session::plugin::update_drive_class_select_screen(&mut s.frame, &s.net, &mut s.session);
    {
        let ha = hud::HudAssets {
            frontend: s.session.frontend_content.as_ref(),
            session: s.session.session_presentation.as_ref(),
            weapons: s.session.prepared_weapons.as_ref().map(|w| w.get()),
            compass: s.session.session_compass.as_ref(),
            ui_images: s.session.active_ui_images.as_ref(),
            player_data: Some(s.session.local_player_data.get()),
        };
        hud::update_ui_setup(&s.frame, &mut s.scene, &mut s.net, &mut s.hud, ha);
    }
    ui::update_menu_stores(&mut s.frame, &s.session, &mut s.ui);
    hud::update_ui_visibility(&s.frame, &mut s.net, &mut s.hud);
    net::schedule::update_edge_8(&s.frame);
    drop(_ui_span);

    // Effects
    audio::update_eq(&s.frame, &s.net, &mut s.audio);
    render_fx::system::update_fx_effects(&s.frame, &s.net, &mut s.audio, &mut s.fx);
    {
        let fa = render_frontend::RenderFrontendAssets {
            weapons: s.session.prepared_weapons.as_ref(),
            models: s.session.prepared_model_content.as_ref(),
            load: Some(&s.session.load_runtime),
        };
        render_frontend::schedule::update_missile_present_state(
            &s.frame,
            &s.net,
            &mut s.audio,
            &mut s.anim,
            &mut s.fx,
            &s.frontend,
            fa,
        );
    }
    audio::update_effects(
        &mut s.frame,
        &mut s.net,
        &mut s.audio,
        s.session.prepared_weapons.as_ref().map(|w| w.get()),
        s.session.loading_screen.as_ref(),
    );
    net::schedule::update_edge_9(&s.frame);

    // Diag
    {
        let mut deps = console_deps!(s);
        console::update_dispatch_begin(&mut s.console, &mut deps);
    }
    session::plugin::update_sync_prediction_metrics(&mut s.frame, &s.net, &mut s.session);
    render_anim::update_sync_fpv_status_to_probe(&mut s.frame, &mut s.anim);
    {
        let mut deps = console_deps!(s);
        console::update_dispatch_menus_and_diag(&mut s.console, &mut deps);
    }
    net::schedule::update_diag(&s.frame, &mut s.net);
    theater::update_diag(
        &mut s.theater,
        &mut s.frame,
        &s.net,
        &s.scene,
        &s.anim,
        &mut s.session,
        &mut s.replay,
        &mut s.ui,
        &s.console,
    );
    {
        let mut deps = console_deps!(s);
        console::update_dispatch_tail(&mut s.console, &mut deps);
    }
    net::schedule::update_edge_10(&s.frame);
}
