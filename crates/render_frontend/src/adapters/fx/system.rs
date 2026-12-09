use std::collections::HashMap;
use std::sync::Arc;

use asset_game::{FxDefinitions, OwnedFxVisual, lookup_fx_color_image};
use dpvs_iw4::pack_mark_mesh_draw_surf;
use entity_iw4::{is_left_hand_fire_event, is_weapon_fire_last_shot_event};
use frame::pose::LocalPose;
use fx::{
    FxMsec, FxSpriteInstance, FxSystemHost, MarkReceiverEnable, PlayResult, axis_from_hit_normal,
};
use fx_iw4::{
    FX_GLASS_SHATTER_FX_PER_FRAME, glass_shatter_fx_fallback, glass_shatter_fx_name,
    laser_post_light_allows, tail_anchor_origin, tail_sprite_axes, tail_sprite_full_extent,
};
use glam::prelude::*;
use net::{PlayerDrawGate, WeaponFirePing};

use crate::presentation_fx::combat::{
    IDENTITY_AXIS, PelletFxPresentation, ShellEjectRequest, explosion_fx_names,
    missile_bolt_target, present_weapon_fx_bolted, try_play_weapon_fx_at_origin,
    try_play_weapon_fx_bolted,
};
use crate::presentation_fx::{
    FireFxOccurrence, FireFxOutcome, FireFxRequest, FxFrameOutcome, FxGeneratedFrame,
    FxUnavailableCause, FxWorldColorImages, HostFxDlights, HostFxPostLights, LaserDvars,
    PreparedFxModels, clear_fx_owned_plans, publish_empty_fx_owned_plans, tick_tracer_beams,
};
use crate::scene::TextureHandle;
use crate::{
    adapters::fx::{
        present::{
            FxDrawCull, FxScene, boot_createfx_effects, build_fx_verts,
            play_named_oriented_at_msec, play_named_oriented_in_world,
            restamp_missing_packed_lighting, spawn_named_oriented_in_world, tick_fx_non_dependent,
            tick_fx_remaining,
        },
        tracer::present_tracer_beams,
        world_mark::FrontendFxScene,
    },
    assemble::drawsurf::{
        FxModelDrawPlan, GfxMarkMeshPlan, GfxMarkSubKey, MaterialGeneration, tan_half_fov_from_clip,
    },
    prepare::scene::{
        WorldModelLightingAtlas,
        lod_settings::LodRampSkinnedDvar,
        model_lighting_cache::{
            ModelLightingOwner, ModelLightingRequest, ModelLightingRequests,
            WorldModelLightingCache,
        },
        world::WorldScene,
    },
};

// Resolve muzzle tags after this frame's weapon poses, before advancing FX.
pub(crate) struct WeaponFireFx(pub(crate) net::EntityWeaponFire);
pub(crate) struct BulletHitFx(pub(crate) net::DispatchedEntityEvent);

pub(crate) struct FxFrameTransaction {
    outcome: FxFrameOutcome,
    _present_span: perf::SpanGuard,
}

fn as_fx_scene<'a>(view: &'a Option<FrontendFxScene<'a>>) -> Option<&'a dyn FxScene> {
    view.as_ref().map(|s| s as &dyn FxScene)
}

fn player_draw_gate(
    frame: &frame::FrameState,
    net: &net::NetState,
    use_predicted: bool,
) -> PlayerDrawGate {
    let local = net.local_present_client.0;
    let eyes = match frame.view_subject {
        frame::ViewSubject::Seat {
            focus: Some(focus), ..
        } => i32::try_from(focus).unwrap_or(0),
        _ => i32::try_from(local.0).unwrap_or(0),
    };
    let player = if use_predicted && !frame.view_subject.in_killcam() {
        net.client_prediction
            .0
            .predicted_local()
            .or_else(|| net.presented.player(local))
    } else {
        net.presented.player(local)
    };
    PlayerDrawGate {
        eyes_entity_num: eyes,
        other_flags: player.map_or(0, |ps| ps.other_flags),
        rendering_third_person: crate::adapters::anim::third_person::presented_is_third_person(
            &net.presented,
            local,
            frame.view_subject.in_killcam(),
            frame.settings.third_person,
        ),
    }
}

fn is_player_view(
    frame: &frame::FrameState,
    net: &net::NetState,
    entity: net::CEntityId,
    use_predicted: bool,
) -> bool {
    let gate = player_draw_gate(frame, net, use_predicted);
    net.centity_slots
        .get_id(entity)
        .is_some_and(|entry| gate.skip_self_fpv(entry.identity.number()))
}

fn resolve_live_bolt_target(
    poses: &crate::presentation_anim::HostDObjPoseFrame,
    entnum: u32,
    bone: u16,
) -> Option<fx::FxBoltTarget> {
    let resolved = poses.resolve_live_bolt(entnum, bone)?;
    Some(fx::FxBoltTarget {
        dobj: entnum,
        bone,
        centity_teleport: resolved.centity_teleport,
        orientation: resolved.orientation?,
    })
}

fn weapon_event_facts(
    weapons: Option<&assets::BoundWeapons<'_>>,
    weapon: u32,
) -> Option<asset_game::WeaponEventFacts> {
    weapons?.row(weapon)?.event_facts()
}

pub(crate) fn run_fx_and_glass_update(
    frame: &frame::FrameState,
    _scene: &crate::scene::RenderSceneState,
    net: &mut net::NetState,
    audio: &mut audio::AudioState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let now = fx.host_fx_system.0.msec_now;
    fx.presented_fire_fx.maintain(now);
    fx.tracer_draw_gate.maintain(now);
    drain_weapon_fire_fx(frame, net, anim, fx, frontend, assets);
    super::flame::tick_flame_streams(net, anim, fx, frontend);
    drain_bullet_hit_fx(net, anim, fx, frontend, assets);
    drain_pellet_fx(net, anim, fx, frontend, assets);
    present_tracker_light(net, anim, fx, frontend);
    drain_tag_fx(anim, fx, frontend);
    boot_createfx_oneshots(net, audio, fx, frontend);
    sync_script_fx(net, fx, frontend);
    crate::assemble::drawsurf::tess::glass::apply_glass_host(net, fx, frontend);
    tick_fx_non_dependent_update(net, audio, fx, frontend);
    crate::assemble::drawsurf::tess::glass::apply_cg_glass_tess(fx, frontend);
}

pub(crate) fn run_tick_fx_remaining_update(
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
) {
    let msec = fx.host_fx_system.0.msec_now;
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return;
    };
    let _fx_update = perf::span!("fx_update", "iw4l.fx");
    let clip_world = net
        .client_collision
        .0
        .has_world_clip()
        .then_some(&net.client_collision.0);
    fx.host_fx_system
        .0
        .refresh_bolt_poses(|dobj, bone| anim.host_dobj_pose_frame.resolve_live_bolt(dobj, bone));
    fx.prepared_elem_infos.0.sync(&catalog.0);
    let view = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    tick_fx_remaining(
        &mut fx.host_fx_system.0,
        &catalog.0,
        &fx.prepared_elem_infos.0,
        msec,
        fx.camera_origin.0,
        clip_world,
        as_fx_scene(&view),
    );
    perf::counter!(
        "fx_elem_live",
        "iw4l.fx",
        f64::from(fx.host_fx_system.0.elem_live_count)
    );
    perf::counter!(
        "fx_elem_alloc_fail",
        "iw4l.fx",
        f64::from(fx.host_fx_system.0.elem_alloc_failures)
    );
}

pub(crate) fn finish_fx_transaction(
    tx: FxFrameTransaction,
    scene: &mut crate::scene::RenderSceneState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
) {
    commit_fx_transaction(tx, scene, fx, frontend);
    super::super::motion_tracker::run_draw_motion_tracker(net, audio, anim, fx, frontend);
}

#[derive(Default)]
pub(crate) struct TrackerLight {
    owner: Option<(sim::ClientId, sim::LifeSequence, u32)>,
    bolt: Option<(u32, u16)>,
}

fn present_tracker_light(
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
) {
    const EFFECT: &str = "misc/light_motion_tracker";
    let local = net.local_present_client.0;
    let owner = net.presented.snapshot().and_then(|snapshot| {
        let meta = snapshot.meta.for_client(local)?;
        let ps = net.presented.player(local)?;
        let weapon = weapon_iw4::get_viewmodel_weapon_index(ps);
        (meta.lifecycle == sim::ClientLifecycle::Alive
            && ps.other_flags & 0x400 == 0
            && anim
                .prepared_fpv
                .table()?
                .motion_tracker(weapon, ps.weapon_primary))
        .then_some((local, meta.life_sequence, weapon))
    });
    let light = &mut frontend.tracker_light;
    if owner != light.owner {
        if light.owner.is_some()
            && let Some((dobj, bone)) = light.bolt
        {
            fx.host_fx_system.0.stop_bolted(EFFECT, dobj, bone);
        }
        light.owner = owner;
        light.bolt = None;
    }
    if owner.is_none() || light.bolt.is_some() {
        return;
    }
    let (Some(target), Some(catalog)) = (
        anim.fpv_bolt_targets.tracker_light,
        fx.prepared_catalog.as_ref(),
    ) else {
        return;
    };
    let view = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    fx.prepared_elem_infos.0.sync(&catalog.0);
    if crate::presentation_fx::present::play_named_bolted_in_world(
        &mut fx.host_fx_system.0,
        &catalog.0,
        &fx.prepared_elem_infos.0,
        asset_game::FxName::engine(EFFECT),
        target,
        as_fx_scene(&view),
    )
    .and_then(PlayResult::handle)
    .is_some()
    {
        light.bolt = Some((target.dobj, target.bone));
    }
}

struct TagLaserLights<'w> {
    post_lights: &'w mut HostFxPostLights,
    fpv_bolts: &'w crate::adapters::anim::fpv_present::FpvBoltTargets,
    remotes: &'w crate::adapters::anim::remote_body::RemoteBodies,
    dvars: &'w LaserDvars,
}

impl TagLaserLights<'_> {
    fn queue(&mut self, view: [f32; 3]) {
        let dvars = *self.dvars;
        let settings = fx_iw4::FxLaserLightSettings {
            enabled: laser_post_light_allows(dvars.light, 1),
            begin_pad: 0.0,
            end_nudge: dvars.end_offset,
            width: dvars.radius,
        };
        let mut push = |target: fx::FxBoltTarget, range: f32| {
            let ray = fx_iw4::FxLaserRay {
                origin: target.orientation.origin,
                direction: target.orientation.axis[0],
                range,
            };
            if let Some(light) = ray.light_from_tag(view, settings) {
                self.post_lights.add(light);
            }
        };
        for target in self.fpv_bolts.laser.into_iter().flatten() {
            push(target, dvars.range_player);
        }
        for body in self.remotes.by_entity.values() {
            if let Some(target) = body.bolts.laser {
                push(target, dvars.range);
            }
        }
    }

    fn take(&mut self) -> Vec<fx_iw4::FxPostLight> {
        std::mem::take(&mut self.post_lights.queued)
    }
}

fn boot_createfx_oneshots(
    net: &net::NetState,
    audio: &audio::AudioState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
) {
    if fx.createfx_booted || !net.game_active.get() {
        return;
    }
    if net
        .last_adopted
        .next()
        .is_some_and(|snap| snap.meta.objectives.scripted_effects)
    {
        fx.createfx_booted = true;
        return;
    }
    let (Some(catalog), Some(emitters)) = (
        fx.prepared_catalog.as_ref(),
        audio.createfx_oneshot_emitters.as_ref(),
    ) else {
        return;
    };
    fx.createfx_booted = true;
    let msec = fx.host_fx_system.0.msec_now;
    if emitters.0.is_empty() {
        return;
    }
    let view = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    fx.prepared_elem_infos.0.sync(&catalog.0);
    let census = boot_createfx_effects(
        &mut fx.host_fx_system.0,
        &catalog.0,
        &fx.prepared_elem_infos.0,
        &emitters.0,
        msec,
        as_fx_scene(&view),
    );
    for failure in &census.failed {
        diag::warn!(World, "fx: CreateFX play_oriented failed — {failure}");
    }
    diag::info!(
        World,
        "fx: CreateFX oneshots — named={} played={} miss_def={} (Billboard/Oriented sprites; Beam/Trail/… still gaps)",
        census.named,
        census.played,
        census.miss_def
    );
}

fn tick_fx_non_dependent_update(
    net: &net::NetState,
    audio: &mut audio::AudioState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
) {
    let msec = fx.host_fx_system.0.msec_now;
    let clip_world = net
        .client_collision
        .0
        .has_world_clip()
        .then_some(&net.client_collision.0);
    {
        let glass_clip = clip_world.map(ClientGlassTrace);
        fx.host_fx_system.0.glass.advance_in_world(
            msec,
            glass_clip.as_ref().map(|g| g as &dyn fx::GlassWorldTrace),
        );
    }
    let mut shatter_fx = 0u32;
    let mut pending_fx = Vec::new();
    for ev in fx.host_fx_system.0.glass.take_events() {
        if !ev.play_oneshot {
            continue;
        }
        if !ev.landing {
            if shatter_fx >= FX_GLASS_SHATTER_FX_PER_FRAME {
                continue;
            }
            shatter_fx = shatter_fx.saturating_add(1);
        }
        let (alias, fallback) = if ev.landing {
            ("glass_pane_shatter", "glass_pane_blowout")
        } else {
            match ev.cause {
                1 => ("glass_pane_blowout", "glass_pane_shatter"),
                2 => ("glass_pane_breakout", "glass_pane_shatter"),
                _ => ("glass_pane_shatter", "glass_pane_blowout"),
            }
        };
        audio
            .alias_commands
            .push(audio::AliasCommand::Play(audio::PlayAlias {
                event: None,
                namespace: asset_core::FamilyId::IW4,
                alias: alias.to_owned(),
                fallback: Some(fallback.to_owned()),
                origin_inches: Some(ev.origin),
                snd_ent: Some(fx_iw4::FX_ENTITYNUM_WORLD),
            }));
        pending_fx.push(ev);
    }
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return;
    };

    fx.host_fx_post_lights.queued.clear();

    fx.host_fx_system.0.mark_receivers = MarkReceiverEnable {
        fx_marks: fx.mark_dvars.fx_marks,
        fx_marks_ents: fx.mark_dvars.fx_marks_ents,
        fx_marks_smodels: fx.mark_dvars.fx_marks_smodels,
    };
    let _fx_update = perf::span!("fx_update", "iw4l.fx");

    fx.prepared_elem_infos.0.sync(&catalog.0);
    let world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    let scene = as_fx_scene(&world);
    for ev in pending_fx {
        let axis = axis_from_hit_normal(ev.normal);
        let spawned = play_oriented_fx(
            &mut fx.host_fx_system.0,
            &catalog.0,
            &fx.prepared_elem_infos.0,
            asset_game::FxName::engine(glass_shatter_fx_name(ev.landing)),
            ev.origin,
            axis,
            scene,
        );
        if spawned.is_none()
            && let Some(fallback) = glass_shatter_fx_fallback(ev.landing)
        {
            let _ = play_oriented_fx(
                &mut fx.host_fx_system.0,
                &catalog.0,
                &fx.prepared_elem_infos.0,
                asset_game::FxName::engine(fallback),
                ev.origin,
                axis,
                scene,
            );
        }
    }
    tick_fx_non_dependent(
        &mut fx.host_fx_system.0,
        &catalog.0,
        &fx.prepared_elem_infos.0,
        msec,
        fx.camera_origin.0,
        clip_world,
        scene,
    );
}

fn play_oriented_fx(
    host: &mut FxSystemHost,
    catalog: &FxDefinitions,
    elem_infos: &crate::adapters::fx::present::FxElemInfoCache,
    name: asset_game::FxName<'_>,
    origin: [f32; 3],
    axis: [[f32; 3]; 3],
    scene: Option<&dyn FxScene>,
) -> Option<PlayResult> {
    play_named_oriented_in_world(host, catalog, elem_infos, name, origin, axis, scene)
}

struct ClientGlassTrace<'a>(&'a sim::CollisionScene);

impl fx::GlassWorldTrace for ClientGlassTrace<'_> {
    fn sweep(&self, start: [f32; 3], end: [f32; 3]) -> Option<fx::GlassWorldContact> {
        let hit = self
            .0
            .trace_static_world(start, end, [0.0; 3], [0.0; 3], sim::MASK_SHOT);
        let startsolid = hit.startsolid != 0;
        if !startsolid && hit.fraction >= 1.0 {
            return None;
        }
        Some(fx::GlassWorldContact {
            fraction: if startsolid { 0.0 } else { hit.fraction },
            end: if startsolid { start } else { hit.endpos },
            normal: hit.normal,
            startsolid,
            pane: sim::glass_piece_from_hit(hit.hit_type, hit.hit_id),
        })
    }
}

pub(crate) fn generate_fx_transaction(
    scene: &crate::scene::RenderSceneState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) -> FxFrameTransaction {
    let _generate_span = perf::span!("fx_generate", "iw4l.fx");
    let present_span = perf::span!("fx_present", "iw4l.fx");
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return FxFrameTransaction {
            outcome: FxFrameOutcome::Unavailable(FxUnavailableCause::CatalogAbsent),
            _present_span: present_span,
        };
    };
    let cam_tf = scene
        .active_camera
        .host_pose()
        .unwrap_or(LocalPose::IDENTITY);
    let mut lasers = TagLaserLights {
        post_lights: &mut fx.host_fx_post_lights,
        fpv_bolts: &anim.fpv_bolt_targets,
        remotes: &anim.remote_bodies,
        dvars: &fx.laser_dvars,
    };
    lasers.queue(cam_tf.translation.to_array());
    fx.host_fx_system.0.generate_world_mark_verts();
    if let (Some(world_scene), Some(models)) = (
        frontend.world_scene.as_ref(),
        frontend.prepared_scene_models.as_ref().map(|p| &p.0),
    ) {
        super::entity_mark::generate(
            &mut fx.host_fx_system.0,
            world_scene,
            &fx.entity_marks,
            &scene.script_models,
            assets.models.map(|state| &state.animations),
            models,
        );
    }

    let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    restamp_missing_packed_lighting(&mut fx.host_fx_system.0, as_fx_scene(&fx_world));
    let scene_view = &scene.prepared_scene_view;
    let frustum_plane_count = scene_view.frustum_planes.len();
    let mut frustum_planes = [[0.0; 4]; 6];
    frustum_planes[..frustum_plane_count].copy_from_slice(&scene_view.frustum_planes);
    let mut out = std::mem::take(&mut fx.verts_scratch);
    let verts_gaps = build_fx_verts(
        &mut fx.host_fx_system.0,
        &catalog.0,
        FxDrawCull {
            elem_draw: fx.mark_dvars.fx_cull_elem_draw,
            planes: &frustum_planes[..frustum_plane_count],
        },
        cam_tf.translation.to_array(),
        &mut out,
        &mut fx.visibility_blocker_scratch,
        &mut fx.sprite_names,
    );
    for def_index in &verts_gaps.lighting_frac_def_indices {
        diag::warn_once!(
            World,
            "elem {def_index} authored lightingFrac with no light grid",
            def_index = *def_index
        );
    }
    let mut vis_write = fx.host_fx_system.0.vis_blocker_write;
    let mut vis_read = fx.host_fx_system.0.vis_blocker_read;
    fx_iw4::vis_blocker_generate_verts(&mut vis_write, &mut vis_read);
    fx.host_fx_system.0.vis_blocker_write = vis_write;
    fx.host_fx_system.0.vis_blocker_read = vis_read;
    tick_tracer_beams(&mut fx.tracer_world, FxMsec(fx.host_fx_system.0.msec_now));

    FxFrameTransaction {
        outcome: FxFrameOutcome::Generated(FxGeneratedFrame {
            out,
            mark_mesh: fx.host_fx_system.0.last_mark_mesh.take(),
            post_lights: lasers.take(),
            tracers: std::mem::take(&mut fx.tracer_world),
            cam_tf,
            frustum_planes,
            frustum_plane_count,
            clip_from_world: Some(scene_view.clip_from_world.to_cols_array()),
            tan_half_fov: Some(tan_half_fov_from_clip(scene_view.clip_from_view)),
            world_present: frontend.world_scene.as_ref().is_some_and(|s| s.spawned),
        }),
        _present_span: present_span,
    }
}

fn push_scene_dlight(
    dlights: &mut HostFxDlights,
    world_present: bool,
    radius: f32,
    build: impl FnOnce() -> lighting_iw4::GfxLightPack,
) {
    if lighting_iw4::add_omni_light_to_scene_allows(
        world_present,
        radius,
        dlights.scene.len() as u32,
    )
    .is_ok()
    {
        dlights.scene.push(build());
    }
}

fn bind_spark_elem(
    catalog: &FxDefinitions,
    catalog_index: u16,
    def_index: u8,
    color_images: &FxWorldColorImages,
    runtime: &MaterialGeneration,
    spark_plan: &mut crate::presentation_fx::FxParticleCloudPlan,
) -> Option<(Option<TextureHandle>, u8, u32)> {
    let Some(asset_id) = spark_elem_asset_id(catalog, catalog_index, def_index) else {
        spark_plan.miss_material = spark_plan.miss_material.saturating_add(1);
        return None;
    };
    match code_mesh_bind_asset(asset_id, color_images, runtime) {
        FxCodeMeshBind::Skip(_) => None,
        FxCodeMeshBind::Ready {
            color,
            sort_key,
            ordinal,
        } => Some((color, sort_key, ordinal)),
    }
}

fn bind_code_mesh_for_draw(
    asset_id: usize,
    color_images: &FxWorldColorImages,
    runtime: &MaterialGeneration,
    plan: &mut crate::presentation_fx::FxCodeMeshPlan,
) -> Option<u32> {
    let FxCodeMeshBind::Ready {
        color,
        sort_key,
        ordinal,
    } = code_mesh_bind_asset(asset_id, color_images, runtime)
    else {
        return None;
    };
    Some(plan.begin_material_draw(color, sort_key, Some(ordinal)))
}

fn commit_fx_transaction(
    transaction: FxFrameTransaction,
    scene: &mut crate::scene::RenderSceneState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
) {
    let _commit_span = perf::span!("fx_commit", "iw4l.fx");
    let runtime = &frontend.material_generation;
    let world_scene = frontend.world_scene.as_ref();
    let FxFrameTransaction {
        outcome,
        _present_span,
    } = transaction;
    clear_fx_owned_plans(
        &mut fx.code_mesh_plan,
        &mut fx.particle_cloud_plan,
        &mut fx.mark_mesh_plan,
    );
    fx.model_staging.0.clear();
    if let Some(prepared) = fx.prepared_model_geometry.as_ref() {
        fx.model_staging.0.use_prepared(prepared);
    } else {
        fx.model_staging.0 = FxModelDrawPlan::default();
    }
    fx.host_fx_dlights.scene.clear();

    fx.host_fx_post_lights.queued.clear();

    let generated = match outcome {
        FxFrameOutcome::Generated(generated) => generated,
        FxFrameOutcome::Unavailable(FxUnavailableCause::CatalogAbsent) => {
            fx.host_fx_system.0.last_mark_mesh = None;
            fill_mark_mesh_plan(
                &mut fx.host_fx_system.0,
                None,
                &mut fx.mark_mesh_plan,
                runtime,
            );
            publish_empty_fx_owned_plans(&mut fx.code_mesh_plan, &mut fx.particle_cloud_plan);
            return;
        }
    };
    let FxGeneratedFrame {
        out,
        mark_mesh,
        post_lights,
        tracers,
        cam_tf,
        frustum_planes,
        frustum_plane_count,
        clip_from_world,
        tan_half_fov,
        world_present,
    } = generated;
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        fx.tracer_world = tracers;
        fx.verts_scratch = out;
        fill_mark_mesh_plan(
            &mut fx.host_fx_system.0,
            None,
            &mut fx.mark_mesh_plan,
            runtime,
        );
        publish_empty_fx_owned_plans(&mut fx.code_mesh_plan, &mut fx.particle_cloud_plan);
        return;
    };

    fill_mark_mesh_plan(
        &mut fx.host_fx_system.0,
        mark_mesh,
        &mut fx.mark_mesh_plan,
        runtime,
    );
    fill_model_plan(
        fx.prepared_models.as_ref(),
        scene.model_lighting_atlas.as_ref(),
        &scene.dyn_atpoint_lookup,
        &scene.lod_ramp_skinned_dvar,
        &mut fx.model_staging.0,
        &out.models,
        world_scene,
        cam_tf.translation,
        &frustum_planes[..frustum_plane_count],
        frontend.world_model_lighting_cache.as_ref(),
        &mut scene.model_lighting_requests,
    );
    fx.model_draw_plan.publish_rebuild(&mut fx.model_staging.0);

    let spot_cone = lighting_iw4::SpotLightConeDvars::register_defaults();
    for light in &out.spot_lights {
        push_scene_dlight(&mut fx.host_fx_dlights, world_present, light.radius, || {
            lighting_iw4::spot_light_pack(
                light.origin,
                light.axis[0],
                light.radius,
                light.color_rgb,
                spot_cone,
            )
        });
    }
    for light in &out.omni_lights {
        push_scene_dlight(&mut fx.host_fx_dlights, world_present, light.radius, || {
            lighting_iw4::omni_light_pack(light.origin, light.radius, light.color_rgb)
        });
    }

    let color_images = &fx.world_color_images;
    let plan = &mut fx.code_mesh_plan;
    let spark_plan = &mut fx.particle_cloud_plan;

    let eye = cam_tf.translation.to_array();
    for light in &post_lights {
        let Some(tess) = fx_iw4::post_light_generate_verts(light, eye) else {
            continue;
        };
        match code_mesh_bind(light.material_name, color_images, runtime) {
            FxCodeMeshBind::Skip(_) => {}
            FxCodeMeshBind::Ready {
                color,
                sort_key,
                ordinal,
            } => {
                let slot = plan.begin_material_draw(color, sort_key, Some(ordinal));
                plan.push_post_light(&tess);
                plan.end_material_draw(slot);
            }
        }
    }

    let batches = &mut fx.sprite_batches;
    let spares = &mut fx.sprite_batch_spares;
    for (sprite_index, sprite) in out.sprites.iter().enumerate() {
        let Some(asset_id) = sprite.material_index else {
            plan.miss_material = plan.miss_material.saturating_add(1);
            continue;
        };
        batches
            .entry((asset_id, sprite.viewmodel))
            .or_insert_with(|| spares.pop().unwrap_or_default())
            .push(sprite_index);
    }

    for (&(asset_id, viewmodel), sprites) in batches.iter() {
        let Some(slot) = bind_code_mesh_for_draw(asset_id, color_images, runtime, plan) else {
            continue;
        };
        plan.draws[slot as usize].viewmodel = viewmodel
            || runtime
                .catalog
                .derived(assets::MaterialIndex::from_order(asset_id))
                .is_some_and(|m| m.camera_region == asset_iw4::CAMERA_REGION_DEPTH_HACK);
        for &sprite_index in sprites {
            let sprite = &out.sprites[sprite_index];
            plan.push_quad(
                sprite_transform(sprite, &cam_tf),
                sprite.color_rgba,
                sprite.atlas,
            );
        }
        plan.end_material_draw(slot);
    }

    for mesh in &out.trail_meshes {
        let Some(asset_id) = mesh.material_index else {
            diag::warn_once!(
                World,
                "a CPU ribbon was refused at the {step}",
                step = "material bind"
            );
            continue;
        };
        let Some(slot) = bind_code_mesh_for_draw(asset_id, color_images, runtime, plan) else {
            continue;
        };
        let vert_used = plan.mesh.vert_used;
        let index_used = plan.mesh.index_used;
        let verts_ok = mesh.verts.iter().all(|v| {
            plan.push_trail_vert(
                v.xyz,
                v.color_rgba,
                v.texcoord_packed,
                v.normal_packed,
                v.tangent_packed,
            )
        });
        if !verts_ok {
            plan.shrink_verts_to(vert_used);
            diag::warn_once!(
                World,
                "a CPU ribbon was refused at the {step}",
                step = "vert reserve"
            );
            plan.end_material_draw(slot);
            continue;
        }
        let index_ok = mesh.index_pairs.as_chunks::<3>().0.iter().all(|chunk| {
            let tris = fx_iw4::trail_index_quad_tris([chunk[0], chunk[1], chunk[2]]);
            let six = [
                vert_used.saturating_add(u32::from(tris[0][0])),
                vert_used.saturating_add(u32::from(tris[0][1])),
                vert_used.saturating_add(u32::from(tris[0][2])),
                vert_used.saturating_add(u32::from(tris[1][0])),
                vert_used.saturating_add(u32::from(tris[1][1])),
                vert_used.saturating_add(u32::from(tris[1][2])),
            ];
            plan.extend_indices(&six)
        });
        if !index_ok {
            plan.shrink_verts_to(vert_used);
            plan.shrink_indices_to(index_used);
            diag::warn_once!(
                World,
                "a CPU ribbon was refused at the {step}",
                step = "index reserve"
            );
            plan.end_material_draw(slot);
            continue;
        }
        if mesh.index_pairs.len() % 3 != 0 {
            diag::warn_once!(
                World,
                "a CPU ribbon was refused at the {step}",
                step = "index reserve"
            );
        }
        plan.end_material_draw(slot);
    }

    present_tracer_beams(
        &tracers,
        &cam_tf,
        clip_from_world,
        tan_half_fov,
        plan,
        |asset_id| code_mesh_bind_asset(asset_id, color_images, runtime),
    );
    fx.tracer_world = tracers;
    frontend.flame_streams.present(
        &cam_tf,
        color_images,
        runtime,
        fx.host_fx_system.0.msec_now,
        plan,
    );

    for spark in &out.spark_clouds {
        if let Some((color, sort_key, ordinal)) = bind_spark_elem(
            &catalog.0,
            spark.catalog_index,
            spark.def_index,
            color_images,
            runtime,
            spark_plan,
        ) {
            spark_plan.begin_material_draw(color, sort_key, Some(ordinal), spark.clouds);
        }
    }
    for cloud in &out.clouds {
        if let Some((color, sort_key, ordinal)) = bind_spark_elem(
            &catalog.0,
            cloud.catalog_index,
            cloud.def_index,
            color_images,
            runtime,
            spark_plan,
        ) {
            spark_plan.begin_material_draw(
                color,
                sort_key,
                Some(ordinal),
                [cloud.cloud, cloud.cloud, cloud.cloud],
            );
        }
    }
    for fountain in &out.fountains {
        if let Some((color, sort_key, ordinal)) = bind_spark_elem(
            &catalog.0,
            fountain.catalog_index,
            fountain.def_index,
            color_images,
            runtime,
            spark_plan,
        ) && spark_plan
            .begin_custom_draw(
                color,
                sort_key,
                Some(ordinal),
                fountain.cloud,
                &fountain.cells,
            )
            .is_none()
        {
            spark_plan.miss_material = spark_plan.miss_material.saturating_add(1);
        }
    }
    spark_plan.bump();
    spark_plan.publish_share();
    plan.bump();
    plan.publish_share();

    for (_, mut indices) in batches.drain() {
        indices.clear();
        spares.push(indices);
    }
    fx.verts_scratch = out;
}

#[allow(clippy::too_many_arguments)]
fn fill_model_plan(
    models: Option<&PreparedFxModels>,
    atlas: Option<&WorldModelLightingAtlas>,
    atpoint: &crate::scene::DynAtPointLookup,
    lod_skinned: &LodRampSkinnedDvar,
    plan: &mut FxModelDrawPlan,
    instances: &[fx::FxModelInstance],
    scene: Option<&WorldScene>,
    camera_origin: Vec3,
    frustum_planes: &[[f32; 4]],
    cache: Option<&WorldModelLightingCache>,
    lighting_requests: &mut ModelLightingRequests,
) {
    if instances.is_empty() {
        return;
    }
    let Some(models) = models.map(|p| &p.0).filter(|c| !c.is_empty()) else {
        return;
    };
    let scene_atlas = scene.and_then(|world| {
        Some(WorldModelLightingAtlas {
            image: world.model_lighting_image.clone()?,
            dims: world.model_lighting_dims?,
        })
    });
    if atlas.or(scene_atlas.as_ref()).is_none() || scene.is_none() || cache.is_none() {
        return;
    }
    let lod_ramp = lod_skinned.args();

    for instance in instances {
        let Some(entry) = models.get_at(instance.model_index) else {
            continue;
        };
        if instance.flags & 0x800 != 0 {
            continue;
        }
        let Some(lod) = crate::assemble::drawsurf::tess::smodel::smodel_camera_lod(
            entry.skel.lod,
            instance.origin,
            instance.scale.abs(),
            Some(camera_origin),
            &lod_ramp,
        ) else {
            continue;
        };
        if entry.skel.radius.is_some_and(|radius| {
            dpvs_iw4::scene_ent_sphere_hides(
                instance.origin,
                radius * instance.scale.abs(),
                frustum_planes,
            )
        }) {
            continue;
        }
        let Some(asset) = plan.asset(instance.model_index, lod) else {
            continue;
        };
        let asset_surfaces = asset.surfaces.clone();
        if !plan.packed_exact() {
            continue;
        }
        let box_half = entry.skel.radius.and_then(|radius| {
            crate::prepare::scene::model_lighting_cache::lighting_box_half(
                &[radius * instance.scale.abs()],
                &[anim_iw4::DOBJ_RADIUS_PARENT_ROOT],
            )
        });
        let lighting = lighting_requests.request(ModelLightingRequest {
            owner: ModelLightingOwner::FxModel(instance.elem_handle),
            origin: instance.origin,
            lookup_fallback: atpoint.fallback(instance.origin, box_half),
            hero_lighting: false,
            less_frequent_lighting: true,
        });
        let world_from_local = Mat4::from_scale_rotation_translation(
            Vec3::splat(instance.scale),
            Quat::from_array(fx_iw4::axis_to_quat(instance.axis)),
            Vec3::from_array(instance.origin),
        );
        let caster_bound = entry
            .skel
            .radius
            .map(|radius| crate::scene::XModelCasterBound {
                origin: instance.origin,
                radius: (radius * instance.scale.abs()).max(1.0),
            });
        for (surface, material) in asset_surfaces {
            plan.push_draw(crate::assemble::drawsurf::tess::xmodel::XModelSurfaceDraw {
                surface,
                material,
                world_from_local,
                lighting_handle: 0,
                pending_lighting: Some(lighting),
                object_id: instance.elem_handle,
                scene_light_index: 0,
                reflection_probe_index: 0,
                packed_lighting: None,
                is_scope: false,
                scene_entnum: None,
                body_client: None,
                caster_bound,
            });
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) enum FxPresentSkip {
    NoOrdinal,
}

pub(crate) enum FxCodeMeshBind {
    Ready {
        color: Option<TextureHandle>,
        sort_key: u8,
        ordinal: u32,
    },
    Skip(FxPresentSkip),
}

fn spark_elem_asset_id(
    catalog: &FxDefinitions,
    catalog_index: u16,
    def_index: u8,
) -> Option<usize> {
    crate::presentation_fx::present::catalog_lookup(catalog, catalog_index)?
        .elems
        .get(def_index as usize)?
        .visuals
        .iter()
        .find_map(OwnedFxVisual::bound_index)
}

fn fill_mark_mesh_plan(
    host: &mut FxSystemHost,
    mesh: Option<Arc<fx::GfxMarkMesh>>,
    plan: &mut GfxMarkMeshPlan,
    runtime: &MaterialGeneration,
) {
    let Some(mesh) = mesh else {
        host.gfx_mark_draw_n = None;

        plan.bump();
        plan.publish_share();
        return;
    };
    plan.vertices = Arc::clone(&mesh.packed);
    Arc::make_mut(&mut plan.indices).reserve(mesh.indices.len());
    let mut skip_why = None;

    let mut admitted = Vec::with_capacity(mesh.surfs.len());
    for surf in &mesh.surfs {
        if surf.index_count == 0 {
            continue;
        }
        let bound = if let Some(asset_id) = host.marks.material_asset_id(surf.mark_slot) {
            mark_mesh_bind_asset(asset_id, runtime)
        } else {
            let Some(name) = host.marks.material_name(surf.mark_slot) else {
                skip_why = Some("no_material");
                continue;
            };
            mark_mesh_bind(name, runtime)
        };
        let Some((sort_key, ordinal)) = bound else {
            skip_why = Some("no_ordinal");
            continue;
        };
        let sub_key = GfxMarkSubKey::from_context(&surf.context);
        let packed = pack_mark_mesh_draw_surf(
            sort_key,
            asset_material::runtime::sort_band(ordinal),
            0,
            sub_key.lmap,
            sub_key.primary_light,
            sub_key.probe,
        )
        .packed;
        admitted.push((
            packed,
            sort_key,
            ordinal,
            sub_key,
            surf.index_start,
            surf.index_count,
        ));
    }
    admitted.sort_by_key(|row| row.0);
    for (_, sort_key, ordinal, sub_key, index_start, index_count) in admitted {
        let first = index_start as usize;
        let Some(indices) = mesh
            .indices
            .get(first..first.saturating_add(index_count as usize))
        else {
            skip_why = Some("range_out_of_mesh");
            continue;
        };
        plan.append_run_indices(sort_key, Some(ordinal), sub_key, indices);
    }
    if mesh.budget.surf_n > 0 && plan.draws.is_empty() && skip_why.is_none() {
        skip_why = Some("empty_range");
    }
    plan.skip_why = skip_why;
    plan.bump();
    host.gfx_mark_draw_n = Some(plan.draws.len() as u32);

    plan.publish_share();
}

fn material_sort_key(
    material: &crate::assemble::drawsurf::RuntimeMaterial,
    key_override: Option<u8>,
) -> u8 {
    key_override
        .or_else(|| {
            material
                .baked_draw_surf
                .map(|packed| dpvs_iw4::GfxDrawSurf { packed }.primary_sort_key())
        })
        .unwrap_or(0)
}

fn mark_mesh_bind_asset(asset_id: usize, runtime: &MaterialGeneration) -> Option<(u8, u32)> {
    let material = runtime
        .catalog
        .derived(assets::MaterialIndex::from_order(asset_id))?;
    let ordinal = runtime
        .catalog
        .parts()
        .sorted_materials
        .ordinal_for_asset_id(asset_id)?;
    Some((material_sort_key(material, None), ordinal.get()))
}

fn mark_mesh_bind(name: &str, runtime: &MaterialGeneration) -> Option<(u8, u32)> {
    let bind = asset_game::material_bind_name(name);
    let ordinal = runtime.catalog.ordinal_for_material_name(bind)?;
    let material = runtime.catalog.material_for_name(bind)?;
    Some((material_sort_key(material, None), ordinal.get()))
}

pub(crate) fn code_mesh_bind(
    material_name: &str,
    color_images: &FxWorldColorImages,
    runtime: &MaterialGeneration,
) -> FxCodeMeshBind {
    let bind = asset_game::material_bind_name(material_name);
    let color = lookup_fx_color_image(&color_images.colors, material_name).cloned();
    let (Some(ordinal), Some(material)) = (
        runtime.catalog.ordinal_for_material_name(bind),
        runtime.catalog.material_for_name(bind),
    ) else {
        return FxCodeMeshBind::Skip(FxPresentSkip::NoOrdinal);
    };
    let key = color_images
        .keys
        .get(material_name)
        .or_else(|| color_images.keys.get(bind))
        .map(|(sort_key, _)| *sort_key);
    FxCodeMeshBind::Ready {
        color,
        sort_key: material_sort_key(material, key),
        ordinal: ordinal.get(),
    }
}

pub(crate) fn code_mesh_bind_asset(
    asset_id: usize,
    color_images: &FxWorldColorImages,
    runtime: &MaterialGeneration,
) -> FxCodeMeshBind {
    let (Some(material), Some(ordinal)) = (
        runtime
            .catalog
            .derived(assets::MaterialIndex::from_order(asset_id)),
        runtime
            .catalog
            .parts()
            .sorted_materials
            .ordinal_for_asset_id(asset_id),
    ) else {
        return FxCodeMeshBind::Skip(FxPresentSkip::NoOrdinal);
    };
    let color = color_images.colors_by_asset.get(&asset_id).cloned();
    let key = color_images
        .keys_by_asset
        .get(&asset_id)
        .map(|(sort_key, _)| *sort_key);
    FxCodeMeshBind::Ready {
        color,
        sort_key: material_sort_key(material, key),
        ordinal: ordinal.get(),
    }
}

fn sprite_transform(sprite: &FxSpriteInstance, cam: &LocalPose) -> LocalPose {
    let spin = Quat::from_rotation_z(sprite.rotation_rad);
    if sprite.elem_type == 0 {
        return LocalPose {
            translation: Vec3::from_array(sprite.origin),
            rotation: cam.rotation * spin,
            scale: Vec3::new(sprite.size0 * 2.0, sprite.size0 * 2.0, 1.0),
        };
    }
    if sprite.elem_type == 2 {
        let origin = tail_anchor_origin(sprite.origin, sprite.vel_dir, sprite.size1);
        let Some(axes) = tail_sprite_axes(sprite.vel_dir, cam.translation.to_array(), origin)
        else {
            return LocalPose {
                translation: Vec3::from_array(origin),
                rotation: cam.rotation,
                scale: Vec3::ZERO,
            };
        };
        let mat = Mat3::from_cols(
            Vec3::from_array(axes[0]).normalize_or_zero(),
            Vec3::from_array(axes[1]).normalize_or_zero(),
            Vec3::from_array(axes[2]).normalize_or_zero(),
        );
        return LocalPose {
            translation: Vec3::from_array(origin),
            rotation: Quat::from_mat3(&mat) * spin,
            scale: Vec3::new(
                tail_sprite_full_extent(sprite.size0),
                tail_sprite_full_extent(sprite.size1),
                1.0,
            ),
        };
    }
    let right = Vec3::from_array(sprite.axis[1]).normalize_or_zero();
    let up = Vec3::from_array(sprite.axis[2]).normalize_or_zero();
    let mat = Mat3::from_cols(right, up, right.cross(up).normalize_or_zero());
    LocalPose {
        translation: Vec3::from_array(sprite.origin),
        rotation: Quat::from_mat3(&mat) * spin,
        scale: Vec3::new(sprite.size0 * 2.0, sprite.size0 * 2.0, 1.0),
    }
}

pub fn on_weapon_fire(
    fire: &net::EntityWeaponFire,
    frame: &frame::FrameState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    if fire.event.payload.event_parm >= 0
        && !anim.remote_bodies.by_entity.contains_key(&fire.entity)
        && let Ok(entnum) = u16::try_from(fire.event.payload.number)
    {
        anim.script_model_bolt_demand.insert(entnum);
    }
    frontend.weapon_fire_fx.push(WeaponFireFx(*fire));

    let identity = net
        .centity_slots
        .get_id(fire.entity)
        .map(|entry| entry.identity);
    let player_view = is_player_view(frame, net, fire.entity, true);
    let sound_bank = audio.sound_bank.as_ref();
    let weapon = fire.event.payload.weapon;
    if let (Some(weapons), Some(bank)) = (weapons.as_ref(), sound_bank)
        && weapons
            .registry()
            .weapon_sound_alias(weapon, asset_game::WeaponSoundSlot::FireStart, &bank.0)
            .is_some()
    {
        audio.flame_fires.push(audio::FlameFire {
            entity: fire.entity,
            weapon,
            player_view,
            origin_inches: fire.event.payload.origin,
        });
    }
    let last_shot = is_weapon_fire_last_shot_event(fire.event.event);
    let alias = identity.and_then(|_| {
        let reg = weapons.as_ref()?.registry();
        let bank = &sound_bank?.0;
        let slot = |s| reg.weapon_sound_alias(weapon, s, bank);
        audio::select_cg_fire_alias(
            last_shot,
            player_view,
            slot(asset_game::WeaponSoundSlot::Fire),
            slot(asset_game::WeaponSoundSlot::FirePlayer),
            slot(asset_game::WeaponSoundSlot::FireLast),
            slot(asset_game::WeaponSoundSlot::FireLastPlayer),
        )
    });
    if let Some(alias) = alias {
        perf::instant!("weapon_fire_audio", "iw4l.sim", |ctx| {
            ctx.arg("entity", fire.entity.to_bits());
            ctx.arg("sequence", i64::from(fire.event.sequence.0));
            ctx.arg("tick", i64::from(fire.event.tick.0));
            ctx.arg("alias", alias);
            ctx.arg("player_view", player_view);
            ctx.arg(
                "domain",
                match fire.event.domain {
                    net::EntityEventDomain::Predicted => "predicted",
                    net::EntityEventDomain::Snapshot => "snapshot",
                    net::EntityEventDomain::Ring => "ring",
                },
            );
        });
        let Some(namespace) = weapons.as_ref().and_then(|w| {
            w.registry()
                .component_namespace_of(weapon, asset_game::WeaponComponent::Sound)
        }) else {
            return;
        };
        audio.weapon_sounds.push(audio::WeaponSound {
            event: Some(audio::AudioEvent::from_entity(fire.entity, &fire.event, 0)),
            namespace,
            alias: alias.to_owned(),
            origin_inches: (!player_view).then_some(fire.event.payload.origin),
            snd_ent: audio::ent_from_number(fire.event.payload.number),
        });
    }
}

fn present_brass_occurrence(
    event: &net::DispatchedEntityEvent,
    eject: ShellEjectRequest<'_>,
    fx: &mut crate::presentation_fx::RenderFxState,
    world_scene: Option<&WorldScene>,
) {
    let msec = fx.host_fx_system.0.msec_now;
    let fx_world = FrontendFxScene::wrap(world_scene, &fx.entity_marks);
    let catalog = fx.prepared_catalog.as_ref();
    fx.presented_fire_fx.execute(
        FireFxRequest::event(event, FireFxOccurrence::Brass, msec),
        || {
            if let Some(catalog) = catalog {
                fx.prepared_elem_infos.0.sync(&catalog.0);
                eject.present(
                    &mut fx.host_fx_system.0,
                    &catalog.0,
                    &mut fx.prepared_elem_infos.0,
                    as_fx_scene(&fx_world),
                )
            } else {
                FireFxOutcome::DependencyRefused("fx_catalog")
            }
        },
    );
}

fn drain_weapon_fire_fx(
    frame: &frame::FrameState,
    net: &mut net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let local_number = i32::try_from(net.local_present_client.0.0).unwrap_or(-1);
    for fire in frontend.weapon_fire_fx.drain(..).map(|record| record.0) {
        let msec = fx.host_fx_system.0.msec_now;
        let weapon = fire.event.payload.weapon;
        let combat_fx = weapons
            .as_ref()
            .and_then(|w| w.registry().combat_fx_of(weapon));
        let player_view = is_player_view(frame, net, fire.entity, false);
        if let Some(stream) = weapons
            .as_ref()
            .and_then(|w| w.registry().flame_stream_of(weapon))
        {
            frontend.flame_streams.note_fire(
                fire.event.payload.number,
                fire.entity,
                player_view,
                stream.view(player_view),
                msec,
            );
        }
        let last_shot = is_weapon_fire_last_shot_event(fire.event.event);

        let muzzle_name = combat_fx.and_then(|cfx| cfx.flash_present(player_view));
        let hand = usize::from(is_left_hand_fire_event(fire.event.event));
        let in_next_snap = net
            .centity_slots
            .get_id(fire.entity)
            .is_some_and(|entry| entry.runtime.in_next_snap());
        let remote_bolts = in_next_snap
            .then(|| anim.remote_bodies.by_entity.get(&fire.entity))
            .flatten()
            .map(|body| &body.bolts);
        let flash_target = if player_view {
            anim.fpv_bolt_targets.flash[hand]
        } else if net.centity_slots.contains_id(fire.entity)
            && anim.remote_bodies.by_entity.contains_key(&fire.entity)
        {
            remote_bolts.and_then(|bolts| bolts.flash)
        } else {
            u32::try_from(fire.event.payload.number)
                .ok()
                .zip(u16::try_from(fire.event.payload.event_parm).ok())
                .and_then(|(entnum, bone)| {
                    resolve_live_bolt_target(&anim.host_dobj_pose_frame, entnum, bone)
                })
        };
        let brass_target = if player_view {
            anim.fpv_bolt_targets.brass[hand]
        } else {
            remote_bolts.and_then(|bolts| bolts.brass)
        };
        if let Some(catalog) = fx.prepared_catalog.as_ref() {
            fx.prepared_elem_infos.0.sync(&catalog.0);
            let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
            fx.presented_fire_fx.execute(
                FireFxRequest::event(&fire.event, FireFxOccurrence::Muzzle, msec),
                || {
                    present_weapon_fx_bolted(
                        &mut fx.host_fx_system.0,
                        &catalog.0,
                        &mut fx.prepared_elem_infos.0,
                        muzzle_name,
                        flash_target,
                        as_fx_scene(&fx_world),
                    )
                },
            );

            let delayed_brass =
                weapon_event_facts(weapons.as_ref(), weapon).is_some_and(|facts| facts.bolt_action);
            if !delayed_brass {
                present_brass_occurrence(
                    &fire.event,
                    ShellEjectRequest {
                        combat_fx,
                        player_view,
                        last_shot,
                        target: brass_target,
                    },
                    fx,
                    frontend.world_scene.as_ref(),
                );
            }
        } else {
            for product in [FireFxOccurrence::Muzzle, FireFxOccurrence::Brass] {
                fx.presented_fire_fx
                    .execute(FireFxRequest::event(&fire.event, product, msec), || {
                        FireFxOutcome::DependencyRefused("fx_catalog")
                    });
            }
        }
        let hide_fire_ping = weapon_event_facts(weapons.as_ref(), weapon)
            .is_some_and(|facts| facts.hides_fire_ping());
        if fire.event.payload.number != local_number && !player_view && !hide_fire_ping {
            net.weapon_fire_ping_bus.pings.push(WeaponFirePing {
                number: fire.event.payload.number,
                origin_xy: [fire.event.payload.origin[0], fire.event.payload.origin[1]],
            });
        }
    }
}

pub fn on_eject_brass(
    brass: &net::EntityEjectBrass,
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let local = net.local_present_client.0;
    let third_person = crate::adapters::anim::third_person::presented_is_third_person(
        &net.presented,
        local,
        frame.view_subject.in_killcam(),
        frame.settings.third_person,
    );
    let combat_fx = weapons
        .as_ref()
        .and_then(|w| w.registry().combat_fx_of(brass.event.payload.weapon));
    let entry = net.centity_slots.get_id(brass.entity);
    let player_view = entry.is_some_and(|e| e.identity.client() == Some(local) && !third_person);
    let hand = usize::from(is_left_hand_fire_event(brass.event.event));
    let target = if player_view {
        anim.fpv_bolt_targets.brass[hand]
    } else {
        entry
            .filter(|e| e.runtime.in_next_snap())
            .and_then(|_| anim.remote_bodies.by_entity.get(&brass.entity))
            .and_then(|body| body.bolts.brass)
    };
    present_brass_occurrence(
        &brass.event,
        ShellEjectRequest {
            combat_fx,
            player_view,
            last_shot: is_weapon_fire_last_shot_event(brass.event.event),
            target,
        },
        fx,
        frontend.world_scene.as_ref(),
    );
}

pub(crate) fn run_tick_missile_present_state(
    net: &net::NetState,
    audio: &mut audio::AudioState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    anim.missile_effects
        .by_entity
        .retain(|id, _| net.centity_slots.contains_id(*id));
    let Some(weapons) = assets
        .weapons
        .map(|p| p.registry())
        .filter(|r| !r.is_empty())
    else {
        return;
    };
    let Some(meshes) = assets
        .models
        .map(|s| &s.projectiles.0)
        .filter(|c| !c.is_empty())
    else {
        return;
    };
    let Some(catalog) = fx.prepared_catalog.as_ref().map(|c| &c.0) else {
        return;
    };
    let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    fx.prepared_elem_infos.0.sync(catalog);
    for row in &anim.missile_occupancy.rows {
        let Some(entnum) = row.entnum else {
            continue;
        };
        let Some(entity) = u16::try_from(entnum)
            .ok()
            .and_then(|number| net.centity_slots.entity_for_number(number))
        else {
            continue;
        };
        let state = anim.missile_effects.by_entity.entry(entity).or_default();
        let mut play = |name: Option<asset_game::FxName<'_>>| {
            let name = name?;
            let target = missile_bolt_target(
                Some(&anim.host_dobj_pose_frame),
                meshes,
                row.namespace,
                &row.name,
                entnum,
            )?;
            Some(try_play_weapon_fx_bolted(
                &mut fx.host_fx_system.0,
                catalog,
                &mut fx.prepared_elem_infos.0,
                Some(name),
                Some(target),
                as_fx_scene(&fx_world),
            ))
        };
        if row.ignited && !state.trail_played {
            state.trail_played =
                play(weapons.proj_trail_of(assets::projectile_visual_donor(row.weapon)))
                    .unwrap_or(false);
        }
        if !state.beacon_played {
            state.beacon_played = play(weapons.proj_beacon_of(row.weapon)).unwrap_or(false);
        }
        if row.ignited && !state.ignition_fx_played {
            state.ignition_fx_played = play(weapons.proj_ignition_of(row.weapon)).unwrap_or(false);
        }
        if row.ignited
            && !state.ignition_played
            && weapons
                .authored_weapon_sound(row.weapon, asset_game::WeaponSoundSlot::ProjIgnition)
                .is_some()
            && let Some(alias) = audio.sound_bank.as_ref().and_then(|bank| {
                weapons.weapon_sound_alias(
                    row.weapon,
                    asset_game::WeaponSoundSlot::ProjIgnition,
                    &bank.0,
                )
            })
            && let Some(namespace) =
                weapons.component_namespace_of(row.weapon, asset_game::WeaponComponent::Sound)
        {
            audio.weapon_sounds.push(audio::WeaponSound {
                event: None,
                namespace,
                alias: alias.to_owned(),
                origin_inches: Some(row.origin),
                snd_ent: Some(entnum),
            });
            state.ignition_played = true;
        }
    }
}

pub fn on_explosion(
    explosion: &net::EntityExplosion,
    audio: &mut audio::AudioState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let weapons = assets.weapons.map(|weapons| weapons.bound());
    let payload = explosion.event.payload;
    let impact_type = weapon_event_facts(weapons.as_ref(), payload.weapon).map(|f| f.impact_type);
    let slot = weapons
        .as_ref()
        .and_then(|w| w.registry().combat_fx_of(payload.weapon))
        .and_then(|cfx| cfx.explosion_present());
    let weapon_namespace = weapons
        .as_ref()
        .and_then(|w| w.registry().identity_namespace_of(payload.weapon));
    let names = explosion_fx_names(
        impact_type,
        payload.surf_type,
        fx.prepared_impact_fx
            .as_ref()
            .and_then(|ifx| ifx.explosion_table(weapon_namespace)),
        slot,
    );
    let axis = if payload.direction == [0.0; 3] {
        IDENTITY_AXIS
    } else {
        axis_from_hit_normal(payload.direction)
    };
    if let Some(catalog) = fx.prepared_catalog.as_ref() {
        fx.prepared_elem_infos.0.sync(&catalog.0);
        let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
        let orientation = fx_iw4::FxOrientation {
            origin: payload.origin,
            axis,
        };
        for name in [names.table, names.slot] {
            try_play_weapon_fx_at_origin(
                &mut fx.host_fx_system.0,
                &catalog.0,
                &mut fx.prepared_elem_infos.0,
                name,
                orientation,
                as_fx_scene(&fx_world),
            );
        }
    }

    let sound_bank = audio.sound_bank.as_ref();
    if explosion.event.event != entity_iw4::EntityEventKind::FLASHBANG_EXPLODE
        && let Some((namespace, alias)) = weapons.as_ref().zip(sound_bank).and_then(|(w, bank)| {
            let ns = w
                .registry()
                .component_namespace_of(payload.weapon, asset_game::WeaponComponent::Sound)?;
            let resolve = asset_audio::audio_family(ns)?.explosion_surfaces?;
            let (alias, fallback) = resolve(impact_type?, payload.surf_type)?;
            let alias = [alias, fallback]
                .into_iter()
                .find(|a| bank.0.sound_in(ns, a).is_some())?;
            Some((ns, alias))
        })
    {
        audio.weapon_sounds.push(audio::WeaponSound {
            event: Some(audio::AudioEvent::from_entity(
                explosion.entity,
                &explosion.event,
                1,
            )),
            namespace,
            alias,
            origin_inches: Some(payload.origin),
            snd_ent: audio::ent_from_number(payload.number),
        });
    }
    let alias = weapons.as_ref().zip(sound_bank).and_then(|(w, bank)| {
        w.registry().weapon_sound_alias(
            payload.weapon,
            asset_game::WeaponSoundSlot::ProjectileExplosion,
            &bank.0,
        )
    });
    if let Some(alias) = alias {
        let Some(namespace) = weapons.as_ref().and_then(|w| {
            w.registry()
                .component_namespace_of(payload.weapon, asset_game::WeaponComponent::Sound)
        }) else {
            return;
        };
        audio.weapon_sounds.push(audio::WeaponSound {
            event: Some(audio::AudioEvent::from_entity(
                explosion.entity,
                &explosion.event,
                0,
            )),
            namespace,
            alias: alias.to_owned(),
            origin_inches: Some(payload.origin),
            snd_ent: audio::ent_from_number(payload.number),
        });
    }
}

pub(crate) fn reset_timeline_fx(
    fx: &mut crate::presentation_fx::RenderFxState,
    world_scene: Option<&WorldScene>,
) {
    if let Some(glass) = world_scene.and_then(|scene| scene.fx_glass.as_ref()) {
        fx.host_fx_system.0.glass.reset(fx::FxGlassInitTables {
            piece_limit: glass.piece_limit as u32,
            geo_data_limit: glass.geo_data_limit as u32,
            init_states: &glass.init_piece_states,
            init_geo: &glass.init_geo_data,
            defs: &glass.defs,
        });
        fx.host_fx_system.0.glass.moved = true;
    }
}

#[derive(Default)]
pub(crate) struct ScriptFxRows(HashMap<u32, ScriptFxRow>);

#[derive(Default)]
struct ScriptFxRow {
    effect: u8,
    start: Option<i32>,
    repeat_ms: i32,
    held: Option<u16>,
    next_ms: i32,
}

impl ScriptFxRow {
    fn sync_trigger(
        &mut self,
        host: &mut FxSystemHost,
        start: Option<i32>,
        repeat_ms: i32,
    ) -> bool {
        if self.start == start && self.repeat_ms == repeat_ms {
            return false;
        }
        if let Some(handle) = self.held.take() {
            host.stop_owned(handle);
        }
        self.start = start;
        self.repeat_ms = repeat_ms;
        if let Some(start) = start {
            self.next_ms = start;
        }
        true
    }
}

fn axis(forward: [f32; 3], up: [f32; 3]) -> [[f32; 3]; 3] {
    let forward = Vec3::from_array(forward);
    let up = Vec3::from_array(up);
    [
        forward.to_array(),
        up.cross(forward).to_array(),
        up.to_array(),
    ]
}

fn sync_script_fx(
    net: &net::NetState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
) {
    let (Some(catalog), Some(snap)) = (fx.prepared_catalog.as_ref(), net.presented.snapshot())
    else {
        return;
    };
    let local = net.local_present_client.0;
    let rows = &mut frontend.script_fx_rows.0;
    let effects = &snap.meta.objectives.effects;
    rows.retain(|id, row| {
        let keep = effects
            .iter()
            .any(|e| e.plays_for(local.0) && e.id == *id && e.effect == row.effect);
        if !keep && let Some(handle) = row.held {
            fx.host_fx_system.0.stop_owned(handle);
        }
        keep
    });
    if effects.is_empty() {
        return;
    }
    let server_now = sim::level_time_ms(snap.view_tick(local));
    let offset = fx.host_fx_system.0.msec_now.wrapping_sub(server_now);
    let eye = Vec3::from_array(fx.camera_origin.0);
    fx.prepared_elem_infos.0.sync(&catalog.0);
    let scene_view = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    let scene = as_fx_scene(&scene_view);
    for effect in effects.iter().filter(|e| e.plays_for(local.0)) {
        let row = rows.entry(effect.id).or_insert_with(|| ScriptFxRow {
            effect: effect.effect,
            ..Default::default()
        });
        let Some(start) = effect.start_ms else {
            row.sync_trigger(&mut fx.host_fx_system.0, None, effect.repeat_ms);
            continue;
        };
        let Some(name) = net.last_adopted.effect_name(effect.effect) else {
            continue;
        };
        let name = catalog.0.map_fx_name(name);
        let axis = axis(effect.forward, effect.up);
        let retriggered = row.sync_trigger(&mut fx.host_fx_system.0, Some(start), effect.repeat_ms);
        if effect.repeat_ms <= 0 {
            if retriggered {
                row.held = spawn_named_oriented_in_world(
                    &mut fx.host_fx_system.0,
                    &catalog.0,
                    &fx.prepared_elem_infos.0,
                    name,
                    fx::FxPlayPose {
                        origin: effect.origin,
                        axis,
                        msec: start.wrapping_add(offset),
                    },
                    scene,
                )
                .and_then(|result| match result {
                    PlayResult::Held { handle } => Some(handle),
                    _ => None,
                });
            }
            continue;
        }
        let behind = server_now.saturating_sub(row.next_ms);
        if behind > effect.repeat_ms.saturating_mul(4) {
            row.next_ms = server_now - behind % effect.repeat_ms;
        }
        while row.next_ms <= server_now {
            let culled = effect.cull_distance > 0.0
                && eye.distance(Vec3::from_array(effect.origin)) > effect.cull_distance;
            if !culled {
                play_named_oriented_at_msec(
                    &mut fx.host_fx_system.0,
                    &catalog.0,
                    &fx.prepared_elem_infos.0,
                    name,
                    fx::FxPlayPose {
                        origin: effect.origin,
                        axis,
                        msec: row.next_ms.wrapping_add(offset),
                    },
                    scene,
                );
            }
            row.next_ms = row.next_ms.saturating_add(effect.repeat_ms);
        }
    }
}

#[derive(Default)]
pub(crate) struct PendingTagFx(Vec<TagFxRequest>);

struct TagFxRequest {
    stop: bool,
    def_name: String,
    entnum: u16,
    bone: u16,
    origin: [f32; 3],
    direction: [f32; 3],
    waited: u8,
}

const TAG_FX_POSE_WAIT: u8 = 8;

fn drain_tag_fx(
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
) {
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return;
    };
    if frontend.pending_tag_fx.0.is_empty() {
        return;
    }
    fx.prepared_elem_infos.0.sync(&catalog.0);
    let scene_view = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    let scene = as_fx_scene(&scene_view);
    let mut waiting = Vec::new();
    for mut request in std::mem::take(&mut frontend.pending_tag_fx.0) {
        let name = catalog.0.map_fx_name(&request.def_name);
        if request.stop {
            waiting.retain(|queued: &TagFxRequest| {
                queued.def_name != request.def_name
                    || queued.entnum != request.entnum
                    || queued.bone != request.bone
            });
            if let Some(effect) = name.resolve(&catalog.0) {
                fx.host_fx_system.0.stop_bolted(
                    effect.name.as_str(),
                    u32::from(request.entnum),
                    request.bone,
                );
            }
            continue;
        }
        match resolve_live_bolt_target(
            &anim.host_dobj_pose_frame,
            u32::from(request.entnum),
            request.bone,
        ) {
            Some(target) => {
                crate::presentation_fx::present::play_named_bolted_in_world(
                    &mut fx.host_fx_system.0,
                    &catalog.0,
                    &fx.prepared_elem_infos.0,
                    name,
                    target,
                    scene,
                );
            }
            None if request.waited < TAG_FX_POSE_WAIT => {
                anim.script_model_bolt_demand.insert(request.entnum);
                request.waited += 1;
                waiting.push(request);
            }
            None => {
                play_named_oriented_in_world(
                    &mut fx.host_fx_system.0,
                    &catalog.0,
                    &fx.prepared_elem_infos.0,
                    name,
                    request.origin,
                    axis_from_hit_normal(request.direction),
                    scene,
                );
            }
        }
    }
    frontend.pending_tag_fx.0 = waiting;
}

pub fn on_play_fx(
    play: &net::EntityPlayFx,
    net: &net::NetState,
    anim: &mut crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
) {
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return;
    };
    let payload = play.event.payload;
    let direction = if payload.direction == [0.0; 3] {
        [0.0, 0.0, 1.0]
    } else {
        payload.direction
    };
    if play.event.event != entity_iw4::EntityEventKind::PLAY_FX {
        let (Ok(entnum), Ok(bone)) = (
            u16::try_from(payload.number),
            u16::try_from(payload.event_parm >> 8),
        ) else {
            return;
        };
        let Some(def_name) = net
            .last_adopted
            .effect_name((payload.event_parm & 0xff) as u8)
            .map(str::to_owned)
        else {
            return;
        };
        anim.script_model_bolt_demand.insert(entnum);
        frontend.pending_tag_fx.0.push(TagFxRequest {
            stop: play.event.event == entity_iw4::EntityEventKind::STOP_FX_ON_TAG,
            def_name,
            entnum,
            bone,
            origin: payload.origin,
            direction,
            waited: 0,
        });
        return;
    }
    let index = u8::try_from(payload.event_parm).unwrap_or(0);
    let owner = (payload.correlation != 0).then_some(payload.correlation);
    let Some(def_name) = net.last_adopted.effect_name(index).map(str::to_owned) else {
        if let Some(owner) = owner {
            fx.presented_vehicle_fx.by_id.insert(
                owner,
                crate::presentation_fx::PresentedVehicleFxRow {
                    fx_spawn: Some("miss_cs"),
                    fx_spawn_def: None,
                },
            );
        }
        return;
    };
    fx.prepared_elem_infos.0.sync(&catalog.0);
    let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    let spawn = match play_named_oriented_in_world(
        &mut fx.host_fx_system.0,
        &catalog.0,
        &fx.prepared_elem_infos.0,
        catalog.0.map_fx_name(&def_name),
        payload.origin,
        axis_from_hit_normal(direction),
        as_fx_scene(&fx_world),
    ) {
        Some(PlayResult::PlayedReleased { .. } | PlayResult::Held { .. }) => "spawned",
        Some(PlayResult::Failed(_)) | None => "miss_def",
    };
    if let Some(owner) = owner {
        fx.presented_vehicle_fx.by_id.insert(
            owner,
            crate::presentation_fx::PresentedVehicleFxRow {
                fx_spawn: Some(spawn),
                fx_spawn_def: Some(def_name),
            },
        );
    }
}

pub fn on_bullet_hit(hit: &net::EntityBulletHit, frontend: &mut crate::RenderFrontendState) {
    frontend.bullet_hit_fx.push(BulletHitFx(hit.event));
}

fn drain_bullet_hit_fx(
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &mut crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    let hits: Vec<net::DispatchedEntityEvent> =
        frontend.bullet_hit_fx.drain(..).map(|h| h.0).collect();
    if hits.is_empty() {
        return;
    }
    let (mut presentation, marks_ref) =
        PelletFxPresentation::from_state(net, anim, fx, assets.weapons.map(|t| &**t));
    let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), marks_ref);
    for hit in hits {
        let payload = hit.payload;
        let now = presentation.now();
        if payload.attacker_entity_num == presentation.local_number()
            && let Some(cause) = payload.fire_cause
        {
            perf::instant!("owner_impact", "iw4l.sim", |ctx| {
                ctx.arg(
                    "source",
                    match hit.domain {
                        net::EntityEventDomain::Predicted => "predicted",
                        _ => "authority",
                    },
                );
                ctx.arg("client", i64::from(cause.client.0));
                ctx.arg("command", i64::from(cause.command.0));
                ctx.arg("pellet", i64::from(payload.pellet));
                ctx.arg("segment", i64::from(payload.segment));
            });
        }
        let record = sim::PelletFxRecord {
            attacker: payload.attacker_entity_num,
            weapon: payload.weapon,
            correlation: payload.correlation,
            fire_cause: payload.fire_cause,
            pellet: payload.pellet,
            segment: payload.segment,
            hand: payload.hand,
            start: payload.origin2,
            end: payload.origin,
            normal: payload.direction,
            surf_type: payload.surf_type,
            surface_flags: payload.surface_flags,
            flesh_flags: payload.event_parm as u8,
        };
        presentation.present(
            FireFxRequest::event(
                &hit,
                FireFxOccurrence::Impact {
                    pellet: payload.pellet,
                    segment: payload.segment,
                },
                now,
            ),
            &record,
            u16::try_from(payload.other_entity_num)
                .ok()
                .filter(|&n| u32::from(n) < fx_iw4::FX_ENTITYNUM_WORLD),
            as_fx_scene(&fx_world),
        );
    }
}

fn drain_pellet_fx(
    net: &mut net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    assets: crate::RenderFrontendAssets<'_>,
) {
    if net.pending_pellet_fx.is_empty() {
        return;
    }
    let records = net.pending_pellet_fx.take();
    let (mut presentation, marks_ref) =
        PelletFxPresentation::from_state(net, anim, fx, assets.weapons.map(|t| &**t));
    let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), marks_ref);
    for record in records {
        let request = FireFxRequest {
            cause: record.fire_cause,
            occurrence: FireFxOccurrence::Impact {
                pellet: record.pellet,
                segment: record.segment,
            },
            now: presentation.now(),
        };
        presentation.present(request, &record, None, as_fx_scene(&fx_world));
    }
}

pub fn on_melee_blood(
    hit: &net::EntityMeleeBlood,
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &mut crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
) {
    let Some(catalog) = fx.prepared_catalog.as_ref() else {
        return;
    };
    let target = if is_player_view(frame, net, hit.entity, false) {
        anim.fpv_bolt_targets.knife[0].or(anim.fpv_bolt_targets.knife[1])
    } else {
        u16::try_from(hit.event.payload.number)
            .ok()
            .and_then(|number| net.centity_slots.entity_for_number(number))
            .and_then(|entity| anim.remote_bodies.by_entity.get(&entity))
            .and_then(|body| body.bolts.knife)
    };
    let fx_world = FrontendFxScene::wrap(frontend.world_scene.as_ref(), &fx.entity_marks);
    try_play_weapon_fx_bolted(
        &mut fx.host_fx_system.0,
        &catalog.0,
        &mut fx.prepared_elem_infos.0,
        Some(asset_game::FxName::engine("impacts/flesh_hit_knife")),
        target,
        as_fx_scene(&fx_world),
    );
}

pub fn on_centity_retired(
    event: &net::CEntityRetired,
    fx: &mut crate::presentation_fx::RenderFxState,
) {
    fx.host_fx_system.0.kill_bolted(u32::from(event.number));
}

#[cfg(test)]
mod script_fx_tests {
    use super::*;

    #[test]
    fn disabling_or_switching_repeat_mode_releases_held_loop() {
        let mut host = FxSystemHost::new();
        let def = fx::FxEffectDefInfo {
            msec_looping_life: 1000,
            looping_count: 0,
            one_shot_count: 0,
            emission_count: 0,
            elems: &[],
        };
        for (next_start, repeat) in [(None, 0), (Some(0), 100)] {
            let handle = fx::spawn_oriented(
                &mut host,
                fx::FxPlayRequest {
                    def_name: "script_loop",
                    pose: fx::FxPlayPose {
                        origin: [0.; 3],
                        axis: fx_iw4::FxOrientFrame::IDENTITY.axis,
                        msec: 0,
                    },
                    wants_spotlight: false,
                    def: Some(def),
                    catalog_index: 0,
                },
            )
            .handle()
            .unwrap();
            let mut row = ScriptFxRow {
                start: Some(0),
                held: Some(handle),
                ..Default::default()
            };
            assert!(row.sync_trigger(&mut host, next_start, repeat));
            assert!(row.held.is_none());
            host.run_garbage_collection();
            assert!(host.slot_for_handle(handle).is_none());
            assert!(!row.sync_trigger(&mut host, next_start, repeat));
        }
    }
}
