pub use render_scene::{
    HostGfxScene, SceneEntSkinInput, SceneEntSkinInputs, SceneEntSkinModel, SceneEntSkinPending,
    SceneEntSkinPendingModel, SceneEntSurfaceCache, ScriptMoverBmodelClaim,
    SpotShadowEntityOriginTrack, SpotShadowSceneOccupancy, expand_scene_ent_pending,
    gfx_scene_spot_shadow_dobj_slots, gfx_scene_spot_shadow_model_slots,
    hide_part_bits_from_tags, occupy_add_bmodel, occupy_add_dobj, occupy_add_dobj_fx,
    occupy_script_brushes, scene_quat_from_angles, scene_quat_from_viewmodel_axes,
    store_scene_ent_pending,
};

use render_scene::AddDObjPose;

pub fn apply_anim_dobj_scene_submissions(
    anim: &render_anim::RenderAnimState,
    frontend: &mut crate::RenderFrontendState,
    scene_state: &mut render_scene::RenderSceneState,
) {
    let scene = &mut scene_state.host_gfx_scene;
    let skin_inputs = &mut scene_state.scene_ent_skin_inputs;
    for submission in anim
        .scene_submissions
        .read(&mut frontend.anim_dobj_scene_submissions_cursor)
    {
        apply_anim_dobj_scene_submission(submission, scene, skin_inputs);
    }
}

fn apply_anim_dobj_scene_submission(
    submission: &crate::adapters::anim::scene_submission::AnimDObjSceneSubmission,
    scene: &mut HostGfxScene,
    skin_inputs: &mut SceneEntSkinInputs,
) {
    occupy_add_dobj_fx(
        &mut scene.scene,
        submission.occupy_model_n as usize,
        submission.has_tree,
        submission.render_fx_flags,
        AddDObjPose {
            origin: submission.origin,
            lighting_origin: submission.lighting_origin,
            radius: submission.radius,
            entnum: submission.entnum,
            quat: submission.quat,
        },
    );
    if submission.store_skin {
        store_scene_ent_pending(
            &mut scene.scene,
            skin_inputs,
            submission.entnum,
            submission
                .models
                .iter()
                .map(|model| SceneEntSkinPendingModel {
                    lod: model.lod,
                    bone_count: model.bone_count,
                    skel: std::sync::Arc::clone(&model.skel),
                })
                .collect(),
            submission.hide_part_bits,
        );
    }
}

pub fn occupy_script_brush_scene(
    frontend: &crate::RenderFrontendState,
    net: &net::NetState,
    scene_state: &mut render_scene::RenderSceneState,
) {
    let Some(world) = frontend.world_scene.as_ref() else {
        return;
    };
    let presented = &net.presented;
    let slots = &net.centity_slots;
    let gfx_scene = &mut scene_state.host_gfx_scene;
    let models = world
        .cull
        .as_ref()
        .map(|cull| cull.brush_models.as_slice())
        .unwrap_or(&[]);
    let at_time = presented
        .snapshot()
        .map(|snapshot| net::ServerTime::from_tick(snapshot.tick).ms())
        .unwrap_or(0);
    let mut live = Vec::new();
    for entry in slots.iter_entries() {
        let cent = &entry.identity;
        let runtime = &entry.runtime;
        let entnum = u32::from(cent.number());
        let dobj_present = gfx_scene.scene.scene_ent_live(entnum);
        let hidden = !dobj_present
            && runtime.next_state.e_type == entity_iw4::ET_SCRIPTMOVER
            && runtime.next_state.solid == entity_iw4::SCRIPT_MOVER_BMODEL_SOLID
            && runtime.next_state.e_flags & entity_iw4::CG_SCRIPT_MOVER_NODRAW != 0;
        if !hidden
            && !entity_iw4::script_mover_add_bmodel(
                runtime.next_state.e_type,
                runtime.next_state.e_flags,
                runtime.next_state.solid,
                dobj_present,
            )
        {
            continue;
        }
        let Ok(model_index) = u32::try_from(runtime.next_state.index) else {
            continue;
        };
        let origin = entity_iw4::evaluate_trajectory(&runtime.current.pos, at_time);
        let angles = entity_iw4::evaluate_trajectory(&runtime.current.apos, at_time);
        live.push(ScriptMoverBmodelClaim {
            model_index,
            origin,
            angles,
            entnum,
            hidden,
        });
    }
    occupy_script_brushes(
        &mut gfx_scene.scene,
        models,
        &world.script_brush_models,
        &live,
    );
}
