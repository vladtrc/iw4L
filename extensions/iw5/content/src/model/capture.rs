use asset_material::MaterialCatalog;
use asset_model::*;
use ext_iw5_fastfile::{ScriptStrings, XModelGeometry, ZoneStream, size as iw5sz};

asset_model::define_native_model_capture_helpers! {
    ff: ext_iw5_fastfile,
    fpv: capture_fpv_skel_iw5,
    body: capture_body_skel_iw5,
    world_weapon: capture_world_weapon_skel_iw5,
    xmodel: capture_xmodel_skel_iw5,
    capture_impl: capture_model_skel_iw5,
    call_impl: |stream, strings, geometry, name, materials| {
        capture_model_skel_iw5(stream, strings, geometry, name, materials, None)
    }
}

pub fn capture_xmodel_skel_iw5_with_shared(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    geometry: XModelGeometry,
    materials: &MaterialCatalog,
    shared: &SharedXModelSurfaces,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    capture_model_skel_iw5(
        stream,
        strings,
        geometry,
        name,
        Some(materials),
        Some(shared),
    )
}

fn capture_model_skel_iw5(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    geometry: XModelGeometry,
    name: String,
    materials: Option<&MaterialCatalog>,
    shared: Option<&SharedXModelSurfaces>,
) -> Option<ModelSkel> {
    let captured_bones =
        capture_bones_from_stream(stream, strings, &geometry, iw5sz::DOBJ_ANIM_MAT)?;
    let pose = capture_pose_from_stream(
        stream,
        &geometry,
        geometry.scale,
        geometry.no_scale_part_bits,
        &captured_bones.bone_name_strs,
        &captured_bones.bones,
        iw5sz::XMODEL_QUAT,
        12,
    );
    let bone_part_classification = read_part_classification(stream, &geometry)?;
    let bone_collision = capture_bone_collision_iw5(stream, geometry);
    let material_at = |surface_index: usize| {
        geometry.material_handles.and_then(|handles| {
            materials?.material_index(asset_material::AssetPointerIdentity {
                block: handles.block,
                offset: handles.offset + (surface_index * stream.pointer_bytes()) as u32,
            })
        })
    };

    let bounds = geometry
        .bounds_mid
        .zip(geometry.bounds_half)
        .filter(|(mid, half)| {
            mid.iter().all(|v| v.is_finite()) && half.iter().all(|v| v.is_finite() && *v >= 0.0)
        });
    let Some(surfaces) = geometry.surfaces else {
        let surfaces_name = stream
            .cstr(geometry.surfaces_name?)
            .ok()?
            .trim_start_matches(',');
        let (source, _) = shared?.0.get(surfaces_name)?;
        if source.surface_vertex_ranges.len() != geometry.surface_count
            || source.vert_skin.iter().any(|skin| {
                skin.bones.iter().enumerate().any(|(index, bone)| {
                    skin.weight_is_nonzero(index) && usize::from(*bone) >= geometry.num_bones
                })
            })
        {
            return None;
        }
        return Some(ModelSkel {
            name,
            bones: captured_bones.bones,
            bone_names: captured_bones.bone_name_strs,
            tag_view: captured_bones.tag_view,
            tag_weapon: captured_bones.tag_weapon,
            pose,
            bone_collision,
            bone_part_classification,
            surface_materials: (0..geometry.surface_count).map(material_at).collect(),
            radius: geometry.radius,
            bounds: bounds.or(source.bounds),
            ..(**source).clone()
        });
    };

    let mut mesh = CapturedMesh::default();
    let mut surface_materials = Vec::with_capacity(geometry.surface_count);
    let mut surface_part_bits = Vec::with_capacity(geometry.surface_count);
    let mut surface_deformed = Vec::with_capacity(geometry.surface_count);
    let mut surface_vert_list_count = Vec::with_capacity(geometry.surface_count);

    for surface_index in 0..geometry.surface_count {
        let surface = surfaces.at(surface_index * stream.layout(iw5sz::XSURFACE, 88));
        let vertex_count = stream.u16_at(surface, 2).ok()? as usize;
        let tri_count = stream.u16_at(surface, 4).ok()? as usize;
        let vert_list_count = stream
            .u32_at(
                surface,
                stream.layout(iw5sz::XSURFACE_VERT_LIST_COUNT_OFF, 48),
            )
            .ok()? as usize;
        let flags = stream.u8_at(surface, iw5sz::XSURFACE_FLAGS_OFF).ok()?;
        surface_deformed.push(Some(flags & iw5sz::XSURFACE_FLAG_DEFORMED != 0));
        surface_vert_list_count.push(Some(u32::try_from(vert_list_count).ok()?));

        let part_bits_off = stream.layout(44, 64);
        let mut part_bits = [0u32; 6];
        for (i, word) in part_bits.iter_mut().enumerate() {
            *word = stream.u32_at(surface, part_bits_off + i * 4).ok()?;
        }
        surface_part_bits.push(part_bits);
        let vertices = resolve_offset_ptr(
            stream,
            surface,
            stream.layout(iw5sz::XSURFACE_VERTS0_OFF, 40),
        )?;
        let triangles = resolve_offset_ptr(stream, surface, iw5sz::XSURFACE_TRI_INDICES_OFF)?;
        let surface_skins = decode_surface_skin_stream(
            stream,
            surface,
            vertex_count,
            vert_list_count,
            geometry.num_bones,
            [
                stream.layout(iw5sz::XSURFACE_VERT_LIST_OFF, 56),
                stream.layout(iw5sz::XSURFACE_VERT_INFO_OFF, 24),
                stream.layout(iw5sz::XRIGID_VERT_LIST, 16),
            ],
            true,
            || {
                if geometry.num_bones > 1 {
                    diag::warn!(
                        Zone,
                        "iw5 xsurface skin: {vertex_count} verts, vertListCount={vert_list_count}, no blend buckets, {} bones — cannot resolve ownership (typed gap)",
                        geometry.num_bones
                    );
                }
            },
        )?;
        append_packed_surface(
            &mut mesh,
            stream,
            vertices,
            triangles,
            &surface_skins[..vertex_count],
            tri_count,
            iw5sz::GFX_PACKED_VERTEX,
        )?;
        surface_materials.push(material_at(surface_index));
    }

    let mut model = build_captured_model_skel(
        name,
        captured_bones,
        pose,
        bone_collision,
        bone_part_classification,
        mesh,
        surface_materials,
        surface_part_bits,
        surface_deformed,
        surface_vert_list_count,
        geometry.radius,
    );
    model.bounds = bounds;
    Some(model)
}

fn capture_bone_collision_iw5(
    stream: &ZoneStream<'_>,
    geometry: XModelGeometry,
) -> Vec<Option<BoneCollision>> {
    let (Some(info), Some(classes)) = (geometry.bone_info, geometry.part_classification) else {
        return Vec::new();
    };
    (0..geometry.num_bones)
        .map(|bone| {
            let row = info.at(bone * iw5sz::XBONE_INFO);
            let radius_sq = stream.f32_at(row, 24).ok()?;
            let midpoint = [
                stream.f32_at(row, 0).ok()?,
                stream.f32_at(row, 4).ok()?,
                stream.f32_at(row, 8).ok()?,
            ];
            let half_size = [
                stream.f32_at(row, 12).ok()?,
                stream.f32_at(row, 16).ok()?,
                stream.f32_at(row, 20).ok()?,
            ];
            let finite = radius_sq.is_finite()
                && radius_sq > 0.0
                && midpoint.iter().all(|v| v.is_finite())
                && half_size.iter().all(|v| v.is_finite() && *v >= 0.0);
            let part_classification = stream.u8_at(classes, bone).ok()?;
            finite.then_some(BoneCollision {
                midpoint,
                half_size,
                radius_sq,
                part_classification,
            })
        })
        .collect()
}

pub fn retain_surfaces(
    shared: &mut SharedXModelSurfaces,
    stream: &ZoneStream<'_>,
    geometry: XModelGeometry,
    skel: std::sync::Arc<ModelSkel>,
) {
    if geometry.surfaces.is_some()
        && let Some(name) = geometry.surfaces_name.and_then(|p| stream.cstr(p).ok())
        && !name.starts_with(',')
    {
        shared.0.insert(name.to_owned(), (skel, 0));
    }
}
