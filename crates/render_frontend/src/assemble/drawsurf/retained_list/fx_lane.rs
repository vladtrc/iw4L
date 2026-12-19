use super::common::{
    item_uses_distortion_lane, mix_draw_membership, push_direct_lane_item, retained_draw_order_tie,
    with_catalog,
};
use crate::assemble::drawsurf::tess::fx::FxCodeMeshPlan;
use crate::assemble::drawsurf::tess::glass::GfxGlassMeshPlan;
use crate::assemble::drawsurf::tess::mark::{GfxMarkMeshPlan, mark_mesh_surface_samplers};
use crate::assemble::drawsurf::tess::particle_cloud::FxParticleCloudPlan;
use dpvs_iw4::{
    pack_code_mesh_draw_surf, pack_glass_mesh_draw_surf, pack_mark_mesh_draw_surf,
    pack_particle_cloud_draw_surf,
};
use render_gpu::contracts::{RetainedDrawItem, RetainedDrawKind};

#[derive(Clone, Debug, Default)]
pub struct FxDrawLane {
    pub(crate) colour: Vec<RetainedDrawItem>,
    pub(crate) emissive: Vec<RetainedDrawItem>,
    pub(crate) distortion: Vec<RetainedDrawItem>,

    pub(crate) membership_revision: u64,
    membership_hash: u64,

    pub(crate) payload_revision: u64,
}

fn glass_depth_order(item: &RetainedDrawItem, eye: [f32; 3], glass: &GfxGlassMeshPlan) -> u32 {
    let RetainedDrawKind::Glass { draw, .. } = item.kind else {
        return 0;
    };
    let Some(origin) = glass.draws.get(draw as usize).map(|d| d.origin) else {
        return 0;
    };
    let dx = origin[0] - eye[0];
    let dy = origin[1] - eye[1];
    let dz = origin[2] - eye[2];
    !(dx * dx + dy * dy + dz * dz).to_bits()
}

fn sort_fx_draw_lane(lane: &mut FxDrawLane, eye: [f32; 3], glass: &GfxGlassMeshPlan) {
    let order = |item: &RetainedDrawItem| {
        (
            item.host_sort_key(),
            glass_depth_order(item, eye, glass),
            retained_draw_order_tie(&item.kind),
        )
    };
    lane.colour.sort_unstable_by_key(order);
    lane.emissive.sort_unstable_by_key(order);
    lane.distortion.sort_unstable_by_key(order);
}

fn payload_revision(
    fx: &FxCodeMeshPlan,
    clouds: &FxParticleCloudPlan,
    marks: &GfxMarkMeshPlan,
    glass: &GfxGlassMeshPlan,
) -> u64 {
    let mut id = crate::assemble::drawsurf::list::CONTENT_ID_SEED;
    for revision in [fx.revision, clouds.revision, marks.revision, glass.revision] {
        crate::assemble::drawsurf::list::mix_content_id(&mut id, revision);
    }
    id
}

/// Digest the admitted, sorted rows, not a second approximation of source
/// membership. A payload refresh and a membership change use one builder.
fn update_membership(
    lane: &mut FxDrawLane,
    generation: asset_material::runtime::MaterialGenerationId,
    distortion_key: Option<u32>,
) {
    use crate::assemble::drawsurf::list::{CONTENT_ID_SEED, mix_content_id};
    let mut id = CONTENT_ID_SEED;
    mix_content_id(&mut id, generation.get());
    mix_content_id(&mut id, distortion_key.map_or(0, |key| u64::from(key) + 1));
    for rows in [&lane.colour, &lane.emissive, &lane.distortion] {
        mix_content_id(&mut id, rows.len() as u64);
        for item in rows {
            mix_draw_membership(&mut id, item);
            if let RetainedDrawKind::MarkMesh {
                lighting_handle,
                packed,
                glass,
                ..
            } = item.kind
            {
                mix_content_id(&mut id, u64::from(lighting_handle));
                mix_content_id(&mut id, u64::from(packed));
                mix_content_id(&mut id, u64::from(glass));
            }
        }
    }
    if lane.membership_hash != id {
        lane.membership_hash = id;
        lane.membership_revision = lane.membership_revision.wrapping_add(1);
    }
}

struct MarkLightingSource<'w> {
    mark_owners: &'w crate::scene::WorldScriptModelStore,
    lighting: &'w crate::prepare::scene::model_lighting_cache::ResolvedModelLightingTable,
    smodel_lighting: Option<&'w crate::prepare::scene::smodel_lighting::WorldSmodelLighting>,
}

impl MarkLightingSource<'_> {
    fn resolve(
        &self,
        sub_key: &mut crate::assemble::drawsurf::tess::mark::GfxMarkSubKey,
    ) -> Option<u32> {
        let handle = if let Some(number) = sub_key.entity {
            use crate::prepare::scene::model_lighting_cache::{
                ModelLightingOwner, ResolvedModelLighting,
            };
            let result = self
                .mark_owners
                .iter()
                .find(|entry| entry.instance.gentity_number == Some(number))
                .and_then(|entry| self.lighting.get(ModelLightingOwner::ScriptModel(entry.id)));
            let Some(ResolvedModelLighting::Seated {
                handle,
                scene_light_index,
                reflection_probe_index,
                ..
            }) = result
            else {
                return None;
            };
            sub_key.primary_light = scene_light_index;
            sub_key.probe = reflection_probe_index;
            handle
        } else if let Some(piece) = sub_key.glass {
            use crate::prepare::scene::model_lighting_cache::{
                ModelLightingOwner, ResolvedModelLighting,
            };
            let Some(ResolvedModelLighting::Seated {
                handle,
                scene_light_index,
                reflection_probe_index,
                ..
            }) = self.lighting.get(ModelLightingOwner::Glass(piece))
            else {
                return None;
            };
            sub_key.primary_light = scene_light_index;
            sub_key.probe = reflection_probe_index;
            handle
        } else if let Some(index) = sub_key.smodel {
            let handle = self
                .smodel_lighting
                .and_then(|l| l.handles.get(index as usize))
                .copied()?;
            u32::from(handle)
        } else {
            0
        };
        Some(handle)
    }
}

pub(crate) fn rebuild_fx_draw_lane_into(
    fx_state: &crate::presentation_fx::RenderFxState,
    frontend: &crate::RenderFrontendState,
    lane: &mut FxDrawLane,
    scene_state: &crate::scene::RenderSceneState,
) {
    let fx = &fx_state.code_mesh_plan;
    let clouds = &fx_state.particle_cloud_plan;
    let marks = &fx_state.mark_mesh_plan;
    let glass = &frontend.glass_mesh_plan;
    let runtime = &frontend.material_generation;
    let mark_lighting = MarkLightingSource {
        mark_owners: &scene_state.script_models,
        lighting: &scene_state.resolved_model_lighting,
        smodel_lighting: frontend.world_smodel_lighting.as_ref(),
    };
    let eye = fx_state.camera_origin.0;
    let distortion_key = frontend
        .world_scene
        .as_ref()
        .and_then(|scene| scene.cull.as_ref())
        .and_then(|cull| cull.sort_key_distortion);
    lane.colour.clear();
    lane.emissive.clear();
    lane.distortion.clear();

    for (i, draw) in fx.draws.iter().enumerate() {
        if draw.index_count == 0 {
            continue;
        }
        let Some(mat) = fx.materials.get(draw.material as usize) else {
            continue;
        };
        let Some(material_sorted_index) = mat.material_sorted_index else {
            continue;
        };
        let key = pack_code_mesh_draw_surf(
            mat.sort_key,
            asset_material::runtime::sort_band(material_sorted_index),
            i as u16,
        )
        .packed;
        let mut mesh_args = [[0.0f32; 4]; 2];
        let n = (draw.arg_count as usize).min(2);
        let start = draw.arg_start as usize;
        for (ai, slot) in mesh_args.iter_mut().enumerate().take(n) {
            if let Some(row) = fx.args.get(start + ai) {
                *slot = *row;
            }
        }
        let item = with_catalog(
            key,
            material_sorted_index,
            RetainedDrawKind::CodeMesh {
                viewmodel: draw.viewmodel,
                draw: i as u32,
                material: draw.material,
                arg_count: n as u8,
                args: mesh_args,
            },
            crate::assemble::drawsurf::SurfaceSamplerInputs::default(),
            &runtime.catalog,
        );
        push_direct_lane_item(
            &mut lane.colour,
            &mut lane.emissive,
            Some(&mut lane.distortion),
            item,
        );
    }

    for (i, draw) in clouds.draws.iter().enumerate() {
        if draw.index_count == 0 {
            continue;
        }
        let Some(mat) = clouds.materials.get(draw.material as usize) else {
            continue;
        };
        let Some(material_sorted_index) = mat.material_sorted_index else {
            continue;
        };
        let key = pack_particle_cloud_draw_surf(
            mat.sort_key,
            asset_material::runtime::sort_band(material_sorted_index),
            i as u16,
        )
        .packed;
        let item = with_catalog(
            key,
            material_sorted_index,
            RetainedDrawKind::ParticleCloud {
                draw: i as u32,
                material: draw.material,
                clouds: draw.clouds,
            },
            crate::assemble::drawsurf::SurfaceSamplerInputs::default(),
            &runtime.catalog,
        );
        push_direct_lane_item(&mut lane.colour, &mut lane.emissive, None, item);
    }

    for (i, draw) in marks.draws.iter().enumerate() {
        if draw.index_count == 0 {
            continue;
        }
        let Some(mat) = marks.materials.get(draw.material as usize) else {
            continue;
        };
        let Some(material_sorted_index) = mat.material_sorted_index else {
            continue;
        };
        let mut sub_key = draw.sub_key;
        let Some(lighting_handle) = mark_lighting.resolve(&mut sub_key) else {
            continue;
        };
        let key = pack_mark_mesh_draw_surf(
            mat.sort_key,
            asset_material::runtime::sort_band(material_sorted_index),
            i as u16,
            sub_key.lmap,
            sub_key.primary_light,
            sub_key.probe,
        )
        .packed;
        let item = with_catalog(
            key,
            material_sorted_index,
            RetainedDrawKind::MarkMesh {
                glass: sub_key.glass.is_some(),
                draw: i as u32,
                material: draw.material,
                packed: sub_key.packed,
                lighting_handle,
            },
            mark_mesh_surface_samplers(sub_key),
            &runtime.catalog,
        );
        push_direct_lane_item(&mut lane.colour, &mut lane.emissive, None, item);
    }

    for (i, draw) in glass.draws.iter().enumerate() {
        if draw.index_count == 0 {
            continue;
        }
        let Some(mat) = glass.materials.get(draw.material as usize) else {
            continue;
        };
        let Some(material_sorted_index) = mat.material_sorted_index else {
            continue;
        };
        let key = pack_glass_mesh_draw_surf(
            mat.sort_key,
            asset_material::runtime::sort_band(material_sorted_index),
            i as u16,
            draw.reflection_probe_index,
        )
        .packed;
        let packed_key = dpvs_iw4::GfxDrawSurf::from_packed(key);
        let item = with_catalog(
            key,
            material_sorted_index,
            RetainedDrawKind::Glass {
                draw: i as u32,
                material: draw.material,
                lighting_handle: draw.lighting_handle,
            },
            crate::assemble::drawsurf::SurfaceSamplerInputs {
                reflection_probe: Some(crate::assemble::drawsurf::SurfaceReflectionProbeId(
                    packed_key.reflection_probe_index(),
                )),
                ..Default::default()
            },
            &runtime.catalog,
        );
        let distortion = if item_uses_distortion_lane(mat.sort_key, distortion_key) {
            Some(&mut lane.distortion)
        } else {
            None
        };
        push_direct_lane_item(&mut lane.colour, &mut lane.emissive, distortion, item);
    }

    sort_fx_draw_lane(lane, eye, glass);
    update_membership(lane, runtime.catalog.generation_id(), distortion_key);
    lane.payload_revision = payload_revision(fx, clouds, marks, glass);
}
