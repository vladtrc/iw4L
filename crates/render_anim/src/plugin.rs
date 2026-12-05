use crate::anim::fpv_prepared::PrepareFpvInputs;
use crate::anim::model_materials::ModelMaterialAdmission;
use crate::{RenderAnimAssets, RenderAnimState};

pub fn pre_update_reset_remote_kits(
    frame: &frame::FrameState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::remote_body::run_reset_remote_kits(anim, assets);
    }
}

pub fn update_dyn_ent_phys(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::dyn_ent_phys::step_phys_world0(scene, net, anim, assets);
    }
}

pub fn update_view_kick_and_screen_effects(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::fpv_present::run_view_kick_and_screen_effects(frame, net, anim, assets);
    }
}

pub fn update_sync_camera_from_presented(
    frame: &mut frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::fpv_present::run_sync_camera_from_presented(
            frame, scene, net, anim, assets,
        );
    }
}

pub fn update_fpv_spawn_tick_place(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &mut net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::fpv_present::run_fpv_spawn_tick_place(frame, scene, net, anim, assets);
    }
}

pub fn update_fpv_stamp_and_skin(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    audio: &mut audio::AudioState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::fpv_present::run_fpv_stamp_and_skin(scene, audio, anim, assets);
    }
}

pub fn update_fpv_dobj_pose(frame: &frame::FrameState, anim: &mut RenderAnimState) {
    if frame.in_match() {
        crate::occupancy::fpv_present::run_fpv_dobj_pose(anim);
    }
}

pub fn update_prepare_fpv_and_materials(
    frame: &frame::FrameState,
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::anim::fpv_prepared::prepare_fpv_compositions(
            PrepareFpvInputs {
                viewer: net.local_presentation(),
                weapons: assets.weapons.map(|t| &**t),
                models: assets.models.map(|t| &**t),
                tess: &scene.tess_materials,
                lighting: scene.model_lighting_atlas.as_ref(),
                load: assets.load,
            },
            &mut anim.prepared_fpv,
        );
        crate::anim::model_materials::prepare_model_materials(
            assets.models,
            assets.weapons,
            assets.scene_models,
            ModelMaterialAdmission {
                tess: &scene.tess_materials,
                atlas: scene.model_lighting_atlas.as_ref(),
                prepared: &mut anim.prepared_model_materials,
            },
        );
    }
}

pub fn update_sync_fpv_held_weapon(
    frame: &mut frame::FrameState,
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::held_sync::sync_fpv_to_held_weapon(frame, scene, net, anim, assets);
    }
}

pub fn update_sync_and_occupy_remote_and_script_models(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::remote_body::run_sync_and_prepare_remote(frame, net, anim, assets);
        crate::occupancy::script_model::run_script_model_occupy(scene, net, anim, assets);
    }
}

pub fn update_occupy_missiles_and_items(
    frame: &frame::FrameState,
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::missile::run_occupy_missile_scene_ents(scene, net, anim, assets);
        crate::occupancy::item::run_occupy_item_scene_ents(net, anim, assets);
    }
}

pub fn update_occupy_fpv_and_remote(
    frame: &frame::FrameState,
    scene: &render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::fpv_present::run_occupy_fpv_scene(frame, scene, net, anim, assets);
        crate::occupancy::remote_body::run_occupy_remote_scene_ents(
            frame, scene, net, anim, assets,
        );
    }
}

pub fn update_begin_remote_body_tess(frame: &frame::FrameState) {
    if frame.in_match() {
        crate::occupancy::remote_body::run_begin_remote_body_tess();
    }
}

pub fn update_pose_bodies_items_missiles(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::remote_body::run_pose_remote_bodies(frame, scene, net, anim, assets);
        crate::occupancy::item::run_pose_items(scene, anim, assets);
        crate::occupancy::missile::run_pose_and_append_missiles(scene, anim, assets);
        crate::occupancy::item::run_append_item_draws(scene, anim, assets);
    }
}

pub fn update_pose_script_models(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    net: &net::NetState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::script_model::run_script_model_pose_and_commit(scene, net, anim, assets);
    }
}

pub fn update_publish_missile_poses(frame: &frame::FrameState, anim: &mut RenderAnimState) {
    if frame.in_match() {
        crate::occupancy::missile::run_publish_missile_dobj_poses(anim);
    }
}

pub fn update_enqueue_remote_body_lighting(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    anim: &mut RenderAnimState,
) {
    if frame.in_match() {
        crate::occupancy::remote_body::run_enqueue_remote_body_lighting(scene, anim);
    }
}

pub fn update_dyn_ent_draw(
    frame: &frame::FrameState,
    scene: &mut render_scene::RenderSceneState,
    anim: &mut RenderAnimState,
    assets: RenderAnimAssets<'_>,
) {
    if frame.in_match() {
        crate::occupancy::dyn_ent::run_dyn_ent_draw(scene, anim, assets);
    }
}

pub fn update_submit_remote_bodies(
    frame: &frame::FrameState,
    scene: &render_scene::RenderSceneState,
    anim: &mut RenderAnimState,
) {
    if frame.in_match() {
        crate::occupancy::remote_body::run_submit_and_finish_bodies(scene, anim);
    }
}

pub fn update_sync_fpv_status_to_probe(
    frame: &mut frame::FrameState,
    anim: &mut RenderAnimState,
) {
    if frame.in_match() {
        crate::occupancy::held_sync::sync_fpv_status_to_probe(frame, anim);
    }
}
