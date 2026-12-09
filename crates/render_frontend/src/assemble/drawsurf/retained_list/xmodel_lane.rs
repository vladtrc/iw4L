use super::common::{merge_presorted_retained, retained_draw_order_tie, with_catalog};
use crate::assemble::drawsurf::tess::xmodel::{
    XMODEL_OBJECT_ID_VIEWMODEL, XModelDrawPlan, XModelProducers,
};
use dpvs_iw4::{
    GfxDrawSurf, SF_XMODEL_RIGID_SKINNED, pack_xmodel_rigid_skinned_draw_surf,
    with_reflection_probe_index,
};
use render_gpu::contracts::{RetainedDrawItem, RetainedDrawKind};

#[derive(Clone, Debug, Default)]
pub struct XModelDrawLane {
    pub(crate) colour: Vec<RetainedDrawItem>,
    pub(crate) emissive: Vec<RetainedDrawItem>,
    pub(crate) distortion: Vec<RetainedDrawItem>,

    dynamic: LaneRows,
    dynents: LaneRows,
    dynent_key: Option<(u64, u64, render_gpu::contracts::SourceRevisions, u64, usize)>,
    dynent_layout: u64,

    pub(crate) membership_revision: u64,
    membership_hash: u64,

    pub(crate) payload_revision: u64,
    pub(crate) merge_packed_n: Option<u32>,
    pub(crate) sorted: u32,
    pub(crate) object_id_standin: u32,
    pub(crate) fx_object_id_exhausted: u32,
    pub(crate) skipped_no_ordinal: u32,
    pub(crate) skipped_no_baked_key: u32,
    pub(crate) skipped_no_lighting: u32,
}

#[derive(Clone, Debug, Default)]
struct LaneRows {
    colour: Vec<RetainedDrawItem>,
    emissive: Vec<RetainedDrawItem>,
    distortion: Vec<RetainedDrawItem>,
    resolved_materials: Vec<Option<(u32, bool)>>,
    sorted: u32,
    object_id_standin: u32,
    skipped_no_ordinal: u32,
    skipped_no_baked_key: u32,
    skipped_no_lighting: u32,
}

fn xmodel_camera_material(
    xmodel: &XModelDrawPlan,
    draw: &crate::assemble::drawsurf::tess::xmodel::XModelSurfaceDraw,
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    thermal: &crate::assemble::drawsurf::thermal_body::ThermalBodySelection,
) -> Option<(u32, bool)> {
    if let Some(ordinal) = thermal.for_draw(draw) {
        let ordinal = *ordinal.as_ref().ok()?;
        let material = catalog.material_for_sorted_ordinal(ordinal)?;
        Some((ordinal, material.takes_model_lighting))
    } else {
        let material = xmodel.materials.get(draw.material as usize)?;
        Some((
            material.material_sorted_index?,
            material.model_lighting_required,
        ))
    }
}

fn xmodel_lane_layout_hash(
    xmodel: &XModelDrawPlan,
    catalog: &crate::assemble::drawsurf::material_runtime::RuntimeMaterialCatalog,
    thermal: &crate::assemble::drawsurf::thermal_body::ThermalBodySelection,
    resolved: &mut Vec<Option<(u32, bool)>>,
    draws: &[crate::scene::XModelSurfaceDraw],
    topology: u64,
    hidden: Option<&std::collections::HashSet<u16>>,
) -> u64 {
    resolved.clear();
    resolved.reserve(draws.len());
    let mut id = crate::assemble::drawsurf::list::CONTENT_ID_SEED;
    crate::assemble::drawsurf::list::mix_content_id(&mut id, catalog.generation_id().get());
    crate::assemble::drawsurf::list::mix_content_id(&mut id, topology);
    crate::assemble::drawsurf::list::mix_content_id(&mut id, draws.len() as u64);
    for draw in draws {
        if hidden.is_some_and(|h| h.contains(&draw.object_id)) {
            resolved.push(None);
            continue;
        }
        crate::assemble::drawsurf::list::mix_content_id(&mut id, u64::from(draw.surface));
        crate::assemble::drawsurf::list::mix_content_id(&mut id, u64::from(draw.material));
        crate::assemble::drawsurf::list::mix_content_id(&mut id, u64::from(draw.object_id));
        crate::assemble::drawsurf::list::mix_content_id(&mut id, u64::from(draw.scene_light_index));
        crate::assemble::drawsurf::list::mix_content_id(
            &mut id,
            u64::from(draw.reflection_probe_index),
        );
        let material = xmodel_camera_material(xmodel, draw, catalog, thermal);
        resolved.push(material);
        let lighting_skip =
            material.is_some_and(|(_, required)| required && draw.lighting_handle == 0);
        crate::assemble::drawsurf::list::mix_content_id(&mut id, u64::from(lighting_skip));
        let ordinal = material
            .map(|(ordinal, _)| u64::from(ordinal))
            .unwrap_or(u64::MAX);
        crate::assemble::drawsurf::list::mix_content_id(&mut id, ordinal);
    }
    id
}

fn sort_xmodel_lane(items: &mut [RetainedDrawItem]) {
    items.sort_unstable_by_key(|item| (item.host_sort_key(), retained_draw_order_tie(&item.kind)));
}

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit split borrows for parallel draw lane rebuild."
)]
pub(crate) fn rebuild_xmodel_draw_lane_into(
    frame: &frame::FrameState,
    net: &net::NetState,
    anim: &crate::presentation_anim::RenderAnimState,
    fx: &crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    xmodel: &mut crate::assemble::drawsurf::tess::xmodel::XModelDrawPlan,
    lane: &mut XModelDrawLane,
    scene_state: &crate::scene::RenderSceneState,
) {
    let sky = frontend.sky_model_draw_plan.as_ref();
    let world = frontend.world_scene.as_ref();
    let prepared = &scene_state.prepared_scene_view;
    let runtime = &frontend.material_generation;
    XModelProducers {
        fpv: &anim.fpv_draw_plan,
        bodies: &anim.remote_body_draw_plan,
        scripts: &anim.script_model_draw_plan,
        missiles: &anim.missile_draw_plan,
        items: &anim.item_draw_plan,
        fx_models: &fx.model_draw_plan,
        dynents: &anim.dyn_ent_draw_plan,
    }
    .merge_into(
        xmodel,
        Some(&scene_state.host_gfx_scene.scene),
        sky.zip(prepared.ready.then_some(prepared.eye))
            .map(|(sky, eye)| (sky, eye, world.and_then(|world| world.portal_view.as_ref()))),
    );

    let presented = &net.presented;
    let effects = &frame.screen_effects_view;
    let thermal = crate::assemble::drawsurf::thermal_body::ThermalBodySelection::new(
        presented,
        effects,
        &runtime.catalog,
    );
    if let Some(name) = xmodel.draws[anim.dyn_ent_draw_plan.draws().len()..]
        .iter()
        .find_map(|draw| match thermal.for_draw(draw) {
            Some(Err(name)) => Some(name),
            _ => None,
        })
    {
        diag::warn_once!(
            World,
            "thermal body material missing: `{name}` not in global catalog",
            name = name.clone()
        );
    }
    // Dynents occupy the first producer slot, so their material and surface
    // indices remain valid across topology changes in every later producer.
    let plan = &anim.dyn_ent_draw_plan;
    let count = plan.draws().len();
    let (dynent_draws, dynamic_draws) = xmodel.draws.split_at(count);
    let key = (
        plan.generation,
        plan.revision,
        plan.revisions,
        runtime.catalog.generation_id().get(),
        count,
    );
    if lane.dynent_key != Some(key) {
        lane.dynent_layout = rebuild_rows(
            &mut lane.dynents,
            xmodel,
            dynent_draws,
            &runtime.catalog,
            &thermal,
            plan.revisions.topology,
            Some(&anim.dyn_ent_draw_locals.camera_hidden_objects),
        );
        lane.dynent_key = Some(key);
    }
    let mut layout = rebuild_rows(
        &mut lane.dynamic,
        xmodel,
        dynamic_draws,
        &runtime.catalog,
        &thermal,
        xmodel.topology_revision,
        None,
    );
    crate::assemble::drawsurf::list::mix_content_id(&mut layout, lane.dynent_layout);
    lane.merge_packed_n = xmodel.packed_vertex_count().map(|n| n as u32);
    lane.fx_object_id_exhausted = xmodel.fx_object_id_exhausted;
    merge_presorted_retained(&lane.dynents.colour, &lane.dynamic.colour, &mut lane.colour);
    merge_presorted_retained(
        &lane.dynents.emissive,
        &lane.dynamic.emissive,
        &mut lane.emissive,
    );
    merge_presorted_retained(
        &lane.dynents.distortion,
        &lane.dynamic.distortion,
        &mut lane.distortion,
    );
    lane.sorted = lane.dynents.sorted.saturating_add(lane.dynamic.sorted);
    lane.object_id_standin = lane
        .dynents
        .object_id_standin
        .saturating_add(lane.dynamic.object_id_standin);
    lane.skipped_no_ordinal = lane
        .dynents
        .skipped_no_ordinal
        .saturating_add(lane.dynamic.skipped_no_ordinal);
    lane.skipped_no_baked_key = lane
        .dynents
        .skipped_no_baked_key
        .saturating_add(lane.dynamic.skipped_no_baked_key);
    lane.skipped_no_lighting = lane
        .dynents
        .skipped_no_lighting
        .saturating_add(lane.dynamic.skipped_no_lighting);
    if lane.membership_hash != layout {
        lane.membership_hash = layout;
        lane.membership_revision = lane.membership_revision.wrapping_add(1);
    }
    lane.payload_revision = xmodel.revision;
    perf::counter!(
        "xmodel_colour_no_lighting",
        "iw4l.render",
        f64::from(lane.skipped_no_lighting)
    );
}

fn rebuild_rows(
    lane: &mut LaneRows,
    xmodel: &XModelDrawPlan,
    draws: &[crate::scene::XModelSurfaceDraw],
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    thermal: &crate::assemble::drawsurf::thermal_body::ThermalBodySelection,
    topology: u64,
    hidden: Option<&std::collections::HashSet<u16>>,
) -> u64 {
    let layout = xmodel_lane_layout_hash(
        xmodel,
        catalog,
        thermal,
        &mut lane.resolved_materials,
        draws,
        topology,
        hidden,
    );
    lane.colour.clear();
    lane.emissive.clear();
    lane.distortion.clear();
    lane.sorted = 0;
    lane.object_id_standin = 0;
    lane.skipped_no_ordinal = 0;
    lane.skipped_no_baked_key = 0;
    lane.skipped_no_lighting = 0;
    for (draw, &resolved) in draws.iter().zip(lane.resolved_materials.iter()) {
        if hidden.is_some_and(|h| h.contains(&draw.object_id)) {
            continue;
        }
        let Some((material_sorted_index, model_lighting_required)) = resolved else {
            lane.skipped_no_ordinal = lane.skipped_no_ordinal.saturating_add(1);
            continue;
        };
        if model_lighting_required && draw.lighting_handle == 0 {
            lane.skipped_no_lighting = lane.skipped_no_lighting.saturating_add(1);
            continue;
        }
        let Some(baked) = catalog
            .material_for_sorted_ordinal(material_sorted_index)
            .and_then(|material| material.baked_draw_surf)
        else {
            lane.skipped_no_baked_key = lane.skipped_no_baked_key.saturating_add(1);
            continue;
        };
        let key = with_reflection_probe_index(
            pack_xmodel_rigid_skinned_draw_surf(GfxDrawSurf::from_packed(baked), draw.object_id),
            draw.reflection_probe_index,
        )
        .packed;
        let key = crate::assemble::drawsurf::with_scene_light_index(key, draw.scene_light_index);
        let packed_key = dpvs_iw4::GfxDrawSurf::from_packed(key);
        debug_assert_eq!(packed_key.surf_type(), SF_XMODEL_RIGID_SKINNED);
        let item = with_catalog(
            key,
            material_sorted_index,
            RetainedDrawKind::XModel {
                portal_slice: None,
                portal_aperture: None,
                surface: draw.surface,
                material: draw.material,
                object_id: draw.object_id,
                world_from_local: draw.world_from_local,
                cull_bounds: None,
                lighting_handle: draw.lighting_handle,
                packed_lighting: draw.packed_lighting,
                is_scope: draw.is_scope,
                scene_entnum: draw.scene_entnum,
            },
            crate::assemble::drawsurf::SurfaceSamplerInputs {
                reflection_probe: Some(crate::assemble::drawsurf::SurfaceReflectionProbeId(
                    packed_key.reflection_probe_index(),
                )),
                ..Default::default()
            },
            catalog,
        );
        lane.distortion.push(item);
        match crate::assemble::drawsurf::frame_product_kind_for_camera_region(item.camera_region) {
            Some(crate::assemble::drawsurf::FrameProductKind::Emissive) => {
                lane.emissive.push(item);
            }
            Some(crate::assemble::drawsurf::FrameProductKind::Colour) => {
                lane.colour.push(item);
            }
            Some(_) | None => {}
        }
        lane.sorted = lane.sorted.saturating_add(1);
        if draw.object_id >= XMODEL_OBJECT_ID_VIEWMODEL {
            lane.object_id_standin = lane.object_id_standin.saturating_add(1);
        }
    }
    sort_xmodel_lane(&mut lane.colour);
    sort_xmodel_lane(&mut lane.emissive);
    sort_xmodel_lane(&mut lane.distortion);
    layout
}
