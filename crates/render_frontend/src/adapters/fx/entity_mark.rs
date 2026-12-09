use crate::presentation_fx::{EntityMarkAttachment, EntityMarkRequest, EntityMarks};
use crate::scene::camera_state::SceneVisibility;
use dpvs_iw4::marks::{FxAllocMarkRequest, FxMarkStagingPoint, FxMarkStagingTri};
use glam::prelude::*;

use crate::prepare::scene::world::{WorldScene, WorldScriptModelInstance};

pub(crate) fn queue(host: &fx::FxSystemHost, marks: &EntityMarks) {
    if !host.mark_receivers.fx_marks_ents {
        return;
    }
    let (
        Some(entity),
        Some(origin),
        Some(axis),
        Some(rotation),
        Some(radius),
        Some(material),
        Some(color),
    ) = (
        host.last_decal_mark_entity,
        host.last_decal_origin,
        host.last_decal_axis,
        host.last_decal_rotation,
        host.last_decal_size0,
        host.last_decal_mat0.as_ref(),
        host.last_decal_color,
    )
    else {
        return;
    };
    marks.lock().pending.push(EntityMarkRequest {
        entity,
        origin,
        axis: fx_iw4::impact_mark_axis(axis, rotation),
        radius,
        material: material.clone(),
        material_asset_id: host.last_decal_mat_index[0],
        color,
    });
}

pub(crate) fn generate(
    host: &mut fx::FxSystemHost,
    scene: &WorldScene,
    marks: &EntityMarks,
    owners: &crate::scene::WorldScriptModelStore,
    xanims: Option<&assets::PreparedXAnims>,
    models: &asset_world::MapXModelSceneCatalog,
) {
    let mut state = marks.lock();
    state.attached.retain(|a| {
        host.marks
            .constructed(a.handle)
            .is_some_and(|m| m.context as u8 == 3 && (m.context >> 16) as u16 == a.entity)
    });
    let pending = std::mem::take(&mut state.pending);
    let before = state.unsupported_triangles;
    let before_receivers = state.unsupported_receivers;
    let mut mesh = host
        .last_mark_mesh
        .take()
        .expect("world mark generation precedes entity marks");
    for entry in owners.iter() {
        let owner = &entry.instance;
        let transform = &entry.pose;
        let visibility = &entry.visibility;
        let Some(entity) = owner.gentity_number else {
            continue;
        };
        if *visibility == SceneVisibility::Hidden {
            continue;
        }
        if !pending.iter().any(|r| r.entity == entity)
            && !state.attached.iter().any(|a| a.entity == entity)
        {
            continue;
        }
        let requested = pending.iter().filter(|r| r.entity == entity).count() as u64;
        if owner.dobj_state.composition.models.is_empty() {
            state.unsupported_receivers += requested;
            continue;
        }
        let Some((specs, skels)) = crate::adapters::anim::script_model::collect_presented_models(
            models,
            &owner.dobj_state,
        ) else {
            state.unsupported_receivers += requested;
            continue;
        };
        let Ok(dobj) = xmodel_runtime::DObj::build(&specs) else {
            state.unsupported_receivers += requested;
            continue;
        };
        let Ok(request) = owner
            .dobj_state
            .resolve_request(|name| xanims?.0.clip(asset_core::FamilyId::IW4, name))
        else {
            state.unsupported_receivers += requested;
            continue;
        };
        let Ok(pose) = xmodel_runtime::pose_dobj(&dobj, &request, transform.to_matrix()) else {
            state.unsupported_receivers += requested;
            continue;
        };
        let skin = dobj.skin_matrices(&pose);
        for request in pending.iter().filter(|r| r.entity == entity) {
            for (model_index, skel) in skels.iter().enumerate() {
                let Some(slot) = dobj.models.get(model_index) else {
                    state.unsupported_receivers += 1;
                    continue;
                };
                let Some(desc) = owner.dobj_state.composition.models.get(model_index) else {
                    state.unsupported_receivers += 1;
                    continue;
                };
                stage(
                    host,
                    scene,
                    &mut state,
                    request,
                    RigidReceiver {
                        owner,
                        skel,
                        skin: &skin,
                        model_index,
                        bone_base: slot.base,
                        model: desc.model.as_str(),
                        revision: owner.dobj_state.composition.revision,
                    },
                    models,
                );
            }
        }
        if !host.mark_receivers.fx_marks || !host.mark_receivers.fx_marks_ents {
            continue;
        }
        for attachment in state.attached.iter().filter(|a| {
            a.entity == entity
                && a.revision == owner.dobj_state.composition.revision
                && owner
                    .dobj_state
                    .composition
                    .models
                    .iter()
                    .any(|m| m.model == a.model)
        }) {
            if owner.dobj_state.hide_part_bits.get(attachment.bone) {
                continue;
            }
            let Some(matrix) = skin.get(attachment.bone).copied() else {
                continue;
            };
            let Some(mark) = host.marks.constructed(attachment.handle).copied() else {
                continue;
            };
            let result = host.marks.append_model_mark(
                std::sync::Arc::make_mut(&mut mesh),
                attachment.handle,
                matrix
                    .transform_point3(Vec3::from_array(mark.origin))
                    .to_array(),
                matrix
                    .transform_vector3(Vec3::from_array(mark.tex_coord_axis))
                    .to_array(),
                &|mut point| {
                    point.xyz = matrix
                        .transform_point3(Vec3::from_array(point.xyz))
                        .to_array();
                    point.normal = matrix
                        .transform_vector3(Vec3::from_array(point.normal))
                        .normalize()
                        .to_array();
                    point
                },
            );
            if result.is_err() {
                break;
            }
        }
    }
    if state.unsupported_triangles != before {
        diag::warn!(
            World,
            "entity marks: {} triangles lack a single rigid bone receiver",
            state.unsupported_triangles - before
        );
    }
    if state.unsupported_receivers != before_receivers {
        diag::warn!(
            World,
            "entity marks: {} requests lack composed rigid pose data",
            state.unsupported_receivers - before_receivers
        );
    }
    host.last_mark_mesh = Some(mesh);
}

struct RigidReceiver<'a> {
    owner: &'a WorldScriptModelInstance,
    skel: &'a asset_model::ModelSkel,
    skin: &'a [Mat4],
    model_index: usize,
    bone_base: usize,
    model: &'a str,
    revision: u32,
}

fn stage(
    host: &mut fx::FxSystemHost,
    scene: &WorldScene,
    state: &mut crate::presentation_fx::EntityMarkStore,
    request: &EntityMarkRequest,
    receiver: RigidReceiver<'_>,
    models: &asset_world::MapXModelSceneCatalog,
) {
    let RigidReceiver {
        owner,
        skel,
        skin,
        model_index,
        bone_base,
        model,
        revision,
    } = receiver;
    let Some(submodel) = u8::try_from(model_index).ok() else {
        state.unsupported_receivers += 1;
        return;
    };
    let model_key = asset_world::MapXModelAssetKey(model.to_string());
    let mark_bits = super::world_mark::runtime_material_for_mark(
        scene,
        request.material_asset_id,
        Some(&request.material),
    )
    .and_then(|m| m.surface_type_bits);
    let planes =
        dpvs_iw4::marks::mark_fragment_clip_planes(request.origin, request.axis, request.radius);
    let mut by_bone =
        std::collections::BTreeMap::<usize, (Vec<FxMarkStagingTri>, Vec<FxMarkStagingPoint>)>::new(
        );
    let mut fragment =
        [dpvs_iw4::marks::FxWorldMarkPoint::ZERO; dpvs_iw4::marks::R_MARK_CHOP_MAX_POINTS];
    for surface in skel.surfaces_for_lod(0) {
        if skel.surface_deformed.get(surface) != Some(&Some(false)) {
            continue;
        }
        let material = models.surface_material(&model_key, surface);
        let (flags, bits) = super::world_mark::receiver_allow_inputs(scene, material);
        if !dpvs_iw4::marks::mark_include_in_world_clip(dpvs_iw4::marks::mark_allow(
            flags, bits, mark_bits,
        )) {
            continue;
        }
        let Some(&(start, count)) = skel.surface_index_ranges.get(surface) else {
            continue;
        };
        let Some(indices) = skel.indices.get(start..start + count) else {
            continue;
        };
        for triangle in indices.as_chunks::<3>().0 {
            let ids = [
                triangle[0] as usize,
                triangle[1] as usize,
                triangle[2] as usize,
            ];
            let Some(weights) = skel.vert_skin.get(ids[0]) else {
                continue;
            };
            let bone = weights.bones[0] as usize;
            if bone > u8::MAX as usize {
                state.unsupported_triangles += 1;
                continue;
            }
            let global = bone_base + bone;
            if !ids.iter().all(|&i| {
                skel.vert_skin
                    .get(i)
                    .is_some_and(|w| w.bones[0] as usize == bone && w.has_only_primary_weight())
            }) {
                state.unsupported_triangles += 1;
                continue;
            }
            if owner.dobj_state.hide_part_bits.get(global) {
                continue;
            }
            let Some(matrix) = skin.get(global).copied() else {
                continue;
            };

            if !matrix
                .to_scale_rotation_translation()
                .0
                .abs_diff_eq(Vec3::ONE, 0.0001)
            {
                state.unsupported_triangles += 1;
                continue;
            }
            let [Some(p0), Some(p1), Some(p2)] = ids.map(|i| skel.positions.get(i).copied()) else {
                continue;
            };
            let world =
                [p0, p1, p2].map(|p| matrix.transform_point3(Vec3::from_array(p)).to_array());
            if dpvs_iw4::marks::mark_is_triangle_rejected(
                request.axis[0],
                world[0],
                world[1],
                world[2],
            ) {
                continue;
            }
            let n = dpvs_iw4::marks::mark_chop_world_triangle_points(
                &planes,
                world[0],
                world[1],
                world[2],
                &mut fragment,
            ) as usize;
            if n < 3 {
                continue;
            }
            let [Some(n0), Some(n1), Some(n2)] = ids.map(|i| skel.normal(i)) else {
                continue;
            };
            let inverse = matrix.inverse();
            for p in &mut fragment[..n] {
                p.xyz = inverse.transform_point3(Vec3::from_array(p.xyz)).to_array();
            }
            let (tris, points) = by_bone.entry(global).or_default();
            let used_t = tris.len() as u32;
            let used_p = points.len() as u32;
            tris.resize(
                dpvs_iw4::marks::R_MARK_FRAGMENTS_MAX_TRIS as usize,
                FxMarkStagingTri::ZERO,
            );
            points.resize(
                dpvs_iw4::marks::R_MARK_FRAGMENTS_MAX_POINTS as usize,
                FxMarkStagingPoint::ZERO,
            );

            let Some(context) = mark_context(request.entity, bone, submodel) else {
                state.unsupported_triangles += 1;
                continue;
            };
            let fragment_result = {
                let mut staging_output = dpvs_iw4::marks::MarkStagingBuffer {
                    used_tri: used_t,
                    used_point: used_p,
                    max_tris: dpvs_iw4::marks::R_MARK_FRAGMENTS_MAX_TRIS,
                    max_points: dpvs_iw4::marks::R_MARK_FRAGMENTS_MAX_POINTS,
                    tris,
                    points,
                };
                staging_output
                    .emit_fragment(
                        &fragment[..n],
                        dpvs_iw4::marks::MarkTriangleAttributes {
                            lightmap_uvs: [[0.0; 2], [0.0; 2], [0.0; 2]],
                            normals: [n0, n1, n2],
                        },
                        context,
                    )
                    .map(|()| (staging_output.used_tri, staging_output.used_point))
            };
            match fragment_result {
                Ok((t, p)) => {
                    tris.truncate(t as usize);
                    points.truncate(p as usize);
                }
                Err(_) => {
                    tris.truncate(used_t as usize);
                    points.truncate(used_p as usize);
                }
            }
        }
    }
    for (bone, (tris, points)) in by_bone {
        if tris.is_empty() {
            continue;
        }
        let inverse = skin[bone].inverse();
        let context = tris[0].context;
        let req = FxAllocMarkRequest {
            any_marks: true,
            tri_count: tris.len() as u32,
            point_count: points.len() as u32,
            origin: inverse
                .transform_point3(Vec3::from_array(request.origin))
                .to_array(),
            radius: request.radius,
            tex_coord_axis: inverse
                .transform_vector3(Vec3::from_array(request.axis[1]))
                .to_array(),
            native_color: request.color,
            material: 0,
            frame_count: host.frame_stamp,
            first_tri_context: u32::from_le_bytes(
                context[..4].try_into().expect("four context bytes"),
            ),
        };
        if let Some(handle) = host.marks.alloc_mark_from_go_callback(req, &tris, &points) {
            host.marks
                .set_material_name(handle, Some(&request.material));
            host.marks
                .set_material_asset_id(handle, request.material_asset_id);
            state.attached.retain(|a| a.handle != handle);
            state.attached.push(EntityMarkAttachment {
                entity: request.entity,
                model: model.to_string(),
                revision,
                bone,
                handle,
            });
        }
    }
}

fn mark_context(entity: u16, local_bone: usize, submodel: u8) -> Option<[u8; 7]> {
    let bone = u8::try_from(local_bone).ok()?;
    Some([3, bone, entity as u8, (entity >> 8) as u8, submodel, 0, 0])
}
