use asset_iw4::size as sz;
use asset_material::MaterialCatalog;
use asset_model::*;
use xmodel_runtime::ModelPoseSrc;
fn copy_packed_vertex_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    vertex: ext_iw5_fastfile::Ptr,
) -> Option<[u8; sz::GFX_PACKED_VERTEX]> {
    let bytes = stream.slice_at(vertex, 0, sz::GFX_PACKED_VERTEX).ok()?;
    bytes.try_into().ok()
}

pub fn capture_fpv_skel_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    strings: &ext_iw5_fastfile::ScriptStrings,
    geometry: ext_iw5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Option<FpvSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    if super::policy::classify(&name) != Some(ModelKind::Fpv) {
        return None;
    }
    capture_model_skel_iw5(stream, strings, geometry, name, materials, None)
}

pub fn capture_world_weapon_skel_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    strings: &ext_iw5_fastfile::ScriptStrings,
    geometry: ext_iw5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    if super::policy::classify(&name) != Some(ModelKind::WorldWeapon) {
        return None;
    }
    capture_model_skel_iw5(stream, strings, geometry, name, materials, None)
}

pub fn capture_xmodel_skel_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    strings: &ext_iw5_fastfile::ScriptStrings,
    geometry: ext_iw5_fastfile::XModelGeometry,
    materials: &MaterialCatalog,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    capture_model_skel_iw5(stream, strings, geometry, name, Some(materials), None)
}

pub fn capture_xmodel_skel_iw5_with_shared(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    strings: &ext_iw5_fastfile::ScriptStrings,
    geometry: ext_iw5_fastfile::XModelGeometry,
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

pub fn capture_body_skel_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    strings: &ext_iw5_fastfile::ScriptStrings,
    geometry: ext_iw5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    if super::policy::classify(&name) != Some(ModelKind::Soldier) {
        return None;
    }
    capture_model_skel_iw5(stream, strings, geometry, name, materials, None)
}

fn capture_model_skel_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    strings: &ext_iw5_fastfile::ScriptStrings,
    geometry: ext_iw5_fastfile::XModelGeometry,
    name: String,
    materials: Option<&MaterialCatalog>,
    shared: Option<&SharedXModelSurfaces>,
) -> Option<ModelSkel> {
    use ext_iw5_fastfile::size as iw5sz;

    let bone_names = geometry.bone_names?;
    let base_mat = geometry.base_mat?;

    let CapturedBones {
        bones,
        bone_name_strs,
        tag_view,
        tag_weapon,
    } = capture_bones(
        geometry.num_bones,
        iw5sz::DOBJ_ANIM_MAT,
        |offset| stream.u16_at(bone_names, offset).ok(),
        |id| strings.get(stream, id).unwrap_or("").to_owned(),
        |offset| stream.f32_at(base_mat, offset).ok(),
    )?;

    let pose = capture_pose_src_iw5(stream, &geometry, &bone_name_strs, &bones);
    let bone_part_classification = match geometry.part_classification {
        Some(classes) => (0..geometry.num_bones)
            .map(|bone| stream.u8_at(classes, bone))
            .collect::<Result<Vec<_>, _>>()
            .ok()?,
        None => Vec::new(),
    };
    let bone_collision = capture_bone_collision_iw5(stream, geometry);
    let material_at = |surface_index: usize| {
        geometry.material_handles.and_then(|handles| {
            materials?.material_index(asset_material::AssetPointerIdentity {
                block: handles.block,
                offset: handles.offset + (surface_index * stream.pointer_bytes()) as u32,
            })
        })
    };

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
            bones,
            bone_names: bone_name_strs,
            tag_view,
            tag_weapon,
            pose,
            bone_collision,
            bone_part_classification,
            surface_materials: (0..geometry.surface_count).map(material_at).collect(),
            radius: geometry.radius,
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
        let vertices = match stream
            .ptr_at(surface, stream.layout(iw5sz::XSURFACE_VERTS0_OFF, 40))
            .ok()?
        {
            ext_iw5_fastfile::ZonePtr::Offset(p) => stream.resolve_alias(p),
            _ => return None,
        };
        let triangles = match stream
            .ptr_at(surface, iw5sz::XSURFACE_TRI_INDICES_OFF)
            .ok()?
        {
            ext_iw5_fastfile::ZonePtr::Offset(p) => stream.resolve_alias(p),
            _ => return None,
        };

        let surface_skins = decode_surface_skin_iw5(
            stream,
            surface,
            vertex_count,
            vert_list_count,
            geometry.num_bones,
        )?;

        mesh.append_surface(
            &surface_skins[..vertex_count],
            tri_count,
            |i| {
                let vertex = vertices.at(i * iw5sz::GFX_PACKED_VERTEX);

                let position = [
                    stream.f32_at(vertex, 0).ok()?,
                    stream.f32_at(vertex, 4).ok()?,
                    stream.f32_at(vertex, 8).ok()?,
                ];
                let packed = copy_packed_vertex_iw5(stream, vertex)?;
                Some((position, packed))
            },
            |off| stream.u16_at(triangles, off).ok(),
        )?;
        surface_materials.push(material_at(surface_index));
    }

    Some(ModelSkel {
        name,
        bones,
        bone_collision,
        bone_part_classification,
        bone_names: bone_name_strs,
        tag_view,
        tag_weapon,
        pose,
        positions: mesh.positions.into(),
        indices: mesh.indices.into(),
        surface_materials,
        surface_vertex_ranges: mesh.surface_vertex_ranges,
        surface_index_ranges: mesh.surface_index_ranges,
        surface_part_bits,
        surface_deformed,
        surface_vert_list_count,
        vert_skin: mesh.vert_skin.into(),
        rigid_verts: mesh.rigid_verts,
        blend_verts: mesh.blend_verts,
        packed_vertices: mesh.packed_vertices.into(),
        radius: geometry.radius,
        bounds: None,
        contents: None,
        coll_lod: 0,
        coll_surfs: Vec::new(),
        movement_brushes: Vec::new(),
        physics_bounds: None,

        mount_tag: None,

        lod: None,
        lod_smc: None,
        lod_part_bits: None,
        lod_surf_span: [(0, 0); 4],
    })
}

fn capture_bone_collision_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    geometry: ext_iw5_fastfile::XModelGeometry,
) -> Vec<Option<BoneCollision>> {
    let (Some(info), Some(classes)) = (geometry.bone_info, geometry.part_classification) else {
        return Vec::new();
    };
    (0..geometry.num_bones)
        .map(|bone| {
            let row = info.at(bone * ext_iw5_fastfile::size::XBONE_INFO);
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
                && midpoint.iter().all(|value| value.is_finite())
                && half_size
                    .iter()
                    .all(|value| value.is_finite() && *value >= 0.0);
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

fn capture_pose_src_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    geometry: &ext_iw5_fastfile::XModelGeometry,
    bone_names: &[String],
    bones: &[BoneBind],
) -> Option<ModelPoseSrc> {
    use ext_iw5_fastfile::size as iw5sz;

    capture_model_pose(
        PoseCaptureGeometry {
            name: geometry
                .name
                .and_then(|p| stream.cstr(p).ok())
                .unwrap_or("")
                .to_owned(),
            num_bones: geometry.num_bones,
            num_root_bones: geometry.num_root_bones,
            scale: geometry.scale,
            no_scale_part_bits: geometry.no_scale_part_bits,
            parent_list: geometry.parent_list,
            quats: geometry.quats,
            trans: geometry.trans,
        },
        bone_names,
        bones,
        iw5sz::XMODEL_QUAT,
        12,
        |p, o| stream.u8_at(p, o).ok(),
        |p, o| stream.i16_at(p, o).ok(),
        |p, o| stream.f32_at(p, o).ok(),
    )
}

fn decode_surface_skin_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    surface: ext_iw5_fastfile::Ptr,
    vertex_count: usize,
    vert_list_count: usize,
    num_bones: usize,
) -> Option<Vec<VertSkin>> {
    use ext_iw5_fastfile::size as iw5sz;

    capture_surface_skin(
        vertex_count,
        vert_list_count,
        num_bones,
        [
            stream.layout(iw5sz::XSURFACE_VERT_LIST_OFF, 56),
            stream.layout(iw5sz::XSURFACE_VERT_INFO_OFF, 24),
            stream.layout(iw5sz::XRIGID_VERT_LIST, 16),
        ],
        true,
        |off| match stream.ptr_at(surface, off).ok()? {
            ext_iw5_fastfile::ZonePtr::Offset(p) => Some(Some(stream.resolve_alias(p))),
            ext_iw5_fastfile::ZonePtr::Null => Some(None),
            _ => None,
        },
        |off| stream.i16_at(surface, off).ok(),
        |p, off| stream.u16_at(p, off).ok(),
        || {
            if num_bones > 1 {
                diag::warn!(
                    Zone,
                    "iw5 xsurface skin: {vertex_count} verts, vertListCount={vert_list_count}, no blend buckets, {num_bones} bones — cannot resolve ownership (typed gap)"
                );
            }
        },
    )
}

pub fn retain_surfaces(
    shared: &mut SharedXModelSurfaces,
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    geometry: ext_iw5_fastfile::XModelGeometry,
    skel: std::sync::Arc<ModelSkel>,
) {
    if geometry.surfaces.is_some()
        && let Some(name) = geometry.surfaces_name.and_then(|p| stream.cstr(p).ok())
        && !name.starts_with(',')
    {
        shared.0.insert(name.to_owned(), (skel, 0));
    }
}
