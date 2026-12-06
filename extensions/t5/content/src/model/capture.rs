use asset_iw4::size as sz;
use asset_material::MaterialCatalog;
use asset_model::*;
use xmodel_runtime::ModelPoseSrc;
fn copy_packed_vertex_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    vertex: ext_t5_fastfile::Ptr,
) -> Option<[u8; sz::GFX_PACKED_VERTEX]> {
    let bytes = stream.slice_at(vertex, 0, sz::GFX_PACKED_VERTEX).ok()?;
    bytes.try_into().ok()
}

pub fn capture_fpv_skel_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    strings: &ext_t5_fastfile::ScriptStrings,
    geometry: ext_t5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    if super::policy::classify(&name) != Some(ModelKind::Fpv) {
        return None;
    }
    capture_model_skel_t5(stream, strings, geometry, name, materials)
}

pub fn capture_body_skel_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    strings: &ext_t5_fastfile::ScriptStrings,
    geometry: ext_t5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    if super::policy::classify(&name) != Some(ModelKind::Soldier) {
        return None;
    }
    capture_model_skel_t5(stream, strings, geometry, name, materials)
}

pub fn capture_world_weapon_skel_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    strings: &ext_t5_fastfile::ScriptStrings,
    geometry: ext_t5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    if super::policy::classify(&name) != Some(ModelKind::WorldWeapon) {
        return None;
    }
    capture_model_skel_t5(stream, strings, geometry, name, materials)
}

pub fn capture_xmodel_skel_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    strings: &ext_t5_fastfile::ScriptStrings,
    geometry: ext_t5_fastfile::XModelGeometry,
    materials: &MaterialCatalog,
) -> Option<ModelSkel> {
    let name = geometry.name.and_then(|p| stream.cstr(p).ok())?.to_owned();
    capture_model_skel_t5(stream, strings, geometry, name, Some(materials))
}

fn capture_model_skel_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    strings: &ext_t5_fastfile::ScriptStrings,
    geometry: ext_t5_fastfile::XModelGeometry,
    name: String,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    const XSURFACE: usize = 68;
    const DOBJ_ANIM_MAT: usize = 32;
    const GFX_PACKED_VERTEX: usize = 32;
    const XRIGID_VERT_LIST: usize = 12;

    let surfaces = geometry.surfaces?;
    let bone_names = geometry.bone_names?;
    let base_mat = geometry.base_mat?;

    let CapturedBones {
        bones,
        bone_name_strs,
        tag_view,
        tag_weapon,
    } = capture_bones(
        geometry.num_bones,
        DOBJ_ANIM_MAT,
        |offset| stream.u16_at(bone_names, offset).ok(),
        |id| strings.get(stream, id).unwrap_or("").to_owned(),
        |offset| stream.f32_at(base_mat, offset).ok(),
    )?;

    let pose = capture_pose_src_t5(stream, &geometry, &bone_name_strs, &bones);

    let mut mesh = CapturedMesh::default();
    let mut surface_materials = Vec::with_capacity(geometry.surface_count);
    let mut surface_part_bits = Vec::with_capacity(geometry.surface_count);
    let mut surface_deformed = Vec::with_capacity(geometry.surface_count);
    let mut surface_vert_list_count = Vec::with_capacity(geometry.surface_count);

    for surface_index in 0..geometry.surface_count {
        let surface = surfaces.at(surface_index * XSURFACE);
        let vert_list_count = stream.u8_at(surface, 1).ok()? as usize;

        surface_deformed.push(Some(stream.u16_at(surface, 2).ok()? & 0x80 != 0));
        surface_vert_list_count.push(Some(vert_list_count as u32));
        let vertex_count = stream.u16_at(surface, 4).ok()? as usize;
        let tri_count = stream.u16_at(surface, 6).ok()? as usize;
        let vertices = match stream.ptr_at(surface, 32).ok()? {
            ext_t5_fastfile::ZonePtr::Offset(p) => stream.resolve_alias(p),
            _ => return None,
        };
        let triangles = match stream.ptr_at(surface, 12).ok()? {
            ext_t5_fastfile::ZonePtr::Offset(p) => stream.resolve_alias(p),
            _ => return None,
        };
        let mut part_bits = [0u32; 6];
        for (i, part_bits_entry) in part_bits[..ext_t5_fastfile::size::XSURFACE_PART_BITS_WORDS]
            .iter_mut()
            .enumerate()
        {
            (*part_bits_entry) = stream
                .u32_at(
                    surface,
                    ext_t5_fastfile::size::XSURFACE_PART_BITS_OFF + i * 4,
                )
                .ok()?;
        }

        let surface_skins = decode_surface_skin_t5(
            stream,
            surface,
            vertex_count,
            vert_list_count,
            geometry.num_bones,
            XRIGID_VERT_LIST,
        )?;

        mesh.append_surface(
            &surface_skins[..vertex_count],
            tri_count,
            |i| {
                let vertex = vertices.at(i * GFX_PACKED_VERTEX);
                let packed = copy_packed_vertex_t5(stream, vertex)?;
                let position = [
                    stream.f32_at(vertex, 0).ok()?,
                    stream.f32_at(vertex, 4).ok()?,
                    stream.f32_at(vertex, 8).ok()?,
                ];

                Some((position, packed))
            },
            |off| stream.u16_at(triangles, off).ok(),
        )?;
        surface_part_bits.push(part_bits);
        surface_materials.push(geometry.material_handles.and_then(|handles| {
            materials?.material_index(asset_material::AssetPointerIdentity {
                block: handles.block,
                offset: handles.offset + (surface_index * 4) as u32,
            })
        }));
    }

    let bone_part_classification = match geometry.part_classification {
        Some(classes) => (0..geometry.num_bones)
            .map(|bone| stream.u8_at(classes, bone))
            .collect::<Result<Vec<_>, _>>()
            .ok()?,
        None => Vec::new(),
    };
    let (bone_collision, coll_surfs) = capture_collision_t5(stream, geometry).or_else(|| {
        diag::warn!(Zone, "T5 XModel {name}: malformed collision payload");
        None
    })?;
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
        contents: Some(geometry.contents),
        coll_lod: geometry.coll_lod,
        coll_surfs,
        movement_brushes: capture_movement_brushes_t5(stream, geometry)?,
        physics_bounds: None,

        mount_tag: None,
        lod: Some(asset_model::ModelLodSelector {
            family: asset_core::FamilyId::new("t5"),
            lod_start: 0,
            num_lods: geometry.num_lods,
            lod_dist: geometry.lod_dist,
        }),
        lod_smc: None,
        lod_part_bits: None,
        lod_surf_span: geometry.lod_surf_span,
    })
}

fn capture_movement_brushes_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    geometry: ext_t5_fastfile::XModelGeometry,
) -> Option<Vec<xmodel_runtime::ModelMovementBrush>> {
    use ext_t5_fastfile::{Ptr, ZonePtr, size};
    let pointer = |p: Ptr, offset| match stream.ptr_at(p, offset).ok()? {
        ZonePtr::Offset(p) => Some(stream.resolve_alias(p)),
        _ => None,
    };
    if geometry.collision_map_count == 0 {
        return Some(Vec::new());
    }
    let maps = geometry.collision_maps?;
    if stream.ptr_at(maps, 0).ok()? == ZonePtr::Null {
        return Some(Vec::new());
    }
    let list = pointer(maps, 0)?;
    let count = stream.u32_at(list, 0).ok()? as usize;
    if count == 0 {
        return Some(Vec::new());
    }
    let geoms = pointer(list, 4)?;
    let mut brushes = Vec::new();
    for i in 0..count {
        let geom = geoms.at(i * size::PHYS_GEOM_INFO);
        if stream.ptr_at(geom, 0).ok()? == ZonePtr::Null {
            continue;
        }
        let brush = pointer(geom, 0)?;
        let mut planes = Vec::new();
        let mut plane_surface_flags = Vec::new();
        for side in 0..2 {
            for axis in 0..3 {
                let mut plane = [0.0; 4];
                plane[axis] = if side == 0 { -1.0 } else { 1.0 };
                plane[3] = stream.f32_at(brush, side * 16 + axis * 4).ok()? * plane[axis];
                planes.push(plane);
                plane_surface_flags.push(stream.u32_at(brush, 60 + (side * 3 + axis) * 4).ok()?);
            }
        }
        let side_count = stream
            .u32_at(brush, size::BRUSH_WRAPPER_NUMSIDES_OFF)
            .ok()? as usize;
        if side_count != 0 {
            let sides = pointer(brush, size::BRUSH_WRAPPER_SIDES_OFF)?;
            for j in 0..side_count {
                let side = sides.at(j * size::CBRUSH_SIDE);
                let plane = pointer(side, 0)?;
                planes.push([
                    stream.f32_at(plane, 0).ok()?,
                    stream.f32_at(plane, 4).ok()?,
                    stream.f32_at(plane, 8).ok()?,
                    stream.f32_at(plane, 12).ok()?,
                ]);
                plane_surface_flags.push(stream.u32_at(side, 8).ok()?);
            }
        }
        brushes.push(xmodel_runtime::ModelMovementBrush {
            planes,
            contents: stream.u32_at(brush, 12).ok()?,
            plane_surface_flags,
        });
    }
    Some(brushes)
}

fn capture_collision_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    geometry: ext_t5_fastfile::XModelGeometry,
) -> Option<(
    Vec<Option<BoneCollision>>,
    Vec<xmodel_runtime::CollSurfCollision>,
)> {
    use ext_t5_fastfile::{Ptr, ZonePtr, size as t5sz};
    let bounds = |row: Ptr, off| {
        let mut midpoint = [0.0; 3];
        let mut half_size = [0.0; 3];
        for axis in 0..3 {
            let min = stream.f32_at(row, off + axis * 4).ok()?;
            let max = stream.f32_at(row, off + 12 + axis * 4).ok()?;
            if !min.is_finite() || !max.is_finite() || min > max {
                return None;
            }
            midpoint[axis] = (min + max) * 0.5;
            half_size[axis] = (max - min) * 0.5;
        }
        Some((midpoint, half_size))
    };
    let mut bones = Vec::new();
    if let Some(info) = geometry.bone_info {
        let classes = geometry.part_classification?;
        for bone in 0..geometry.num_bones {
            let row = info.at(bone * t5sz::XBONE_INFO);

            let radius_sq = stream.f32_at(row, 36).ok()?;
            if radius_sq == 0.0 {
                bones.push(None);
                continue;
            }
            if !radius_sq.is_finite() || radius_sq < 0.0 {
                return None;
            }
            let (midpoint, half_size) = bounds(row, 0)?;
            bones.push(Some(BoneCollision {
                midpoint,
                half_size,
                radius_sq,
                part_classification: stream.u8_at(classes, bone).ok()?,
            }));
        }
    }
    let mut surfs = Vec::with_capacity(geometry.num_coll_surfs);
    if geometry.num_coll_surfs != 0 {
        let arr = geometry.coll_surfs?;
        for i in 0..geometry.num_coll_surfs {
            let row = arr.at(i * t5sz::XMODEL_COLL_SURF);
            let (midpoint, half_size) = bounds(row, 8)?;
            let bone = u16::try_from(stream.i32_at(row, 32).ok()?).ok()?;
            if usize::from(bone) >= geometry.num_bones {
                return None;
            }
            let num = usize::try_from(stream.i32_at(row, 4).ok()?).ok()?;
            let mut tris = Vec::with_capacity(num);
            if num != 0 {
                let ZonePtr::Offset(arr) = stream.ptr_at(row, 0).ok()? else {
                    return None;
                };
                let arr = stream.resolve_alias(arr);
                for i in 0..num {
                    let tri = arr.at(i * t5sz::XMODEL_COLL_TRI);
                    let vec4 = |off| {
                        let mut v = [0.0; 4];
                        for (j, value) in v.iter_mut().enumerate() {
                            *value = stream.f32_at(tri, off + j * 4).ok()?;
                            if !value.is_finite() {
                                return None;
                            }
                        }
                        Some(v)
                    };
                    tris.push(xmodel_runtime::CollTri {
                        plane: vec4(0)?,
                        svec: vec4(16)?,
                        tvec: vec4(32)?,
                    });
                }
            }
            surfs.push(xmodel_runtime::CollSurfCollision {
                bone,
                contents: stream.u32_at(row, 36).ok()?,
                surf_flags: stream.u32_at(row, 40).ok()?,
                midpoint,
                half_size,
                tris,
            });
        }
    }
    Some((bones, surfs))
}

fn capture_pose_src_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    geometry: &ext_t5_fastfile::XModelGeometry,
    bone_names: &[String],
    bones: &[BoneBind],
) -> Option<ModelPoseSrc> {
    use ext_t5_fastfile::size as t5sz;

    capture_model_pose(
        PoseCaptureGeometry {
            name: geometry
                .name
                .and_then(|p| stream.cstr(p).ok())
                .unwrap_or("")
                .to_owned(),
            num_bones: geometry.num_bones,
            num_root_bones: geometry.num_root_bones,
            scale: 1.0,
            no_scale_part_bits: [0; 6],
            parent_list: geometry.parent_list,
            quats: geometry.quats,
            trans: geometry.trans,
        },
        bone_names,
        bones,
        t5sz::XMODEL_QUAT,
        t5sz::XMODEL_TRANS_STRIDE,
        |p, o| stream.u8_at(p, o).ok(),
        |p, o| stream.i16_at(p, o).ok(),
        |p, o| stream.f32_at(p, o).ok(),
    )
}

fn decode_surface_skin_t5(
    stream: &ext_t5_fastfile::ZoneStream<'_>,
    surface: ext_t5_fastfile::Ptr,
    vertex_count: usize,
    vert_list_count: usize,
    num_bones: usize,
    rigid_stride: usize,
) -> Option<Vec<VertSkin>> {
    capture_surface_skin(
        vertex_count,
        vert_list_count,
        num_bones,
        [40, 16, rigid_stride],
        false,
        |off| match stream.ptr_at(surface, off).ok()? {
            ext_t5_fastfile::ZonePtr::Offset(p) => Some(Some(stream.resolve_alias(p))),
            ext_t5_fastfile::ZonePtr::Null => Some(None),
            _ => None,
        },
        |off| stream.i16_at(surface, off).ok(),
        |p, off| stream.u16_at(p, off).ok(),
        || {},
    )
}
