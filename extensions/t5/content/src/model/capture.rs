use asset_material::MaterialCatalog;
use asset_model::*;
use ext_t5_fastfile::{Ptr, ScriptStrings, XModelGeometry, ZonePtr, ZoneStream, size as t5sz};

asset_model::define_native_model_capture_helpers! {
    ff: ext_t5_fastfile,
    fpv: capture_fpv_skel_t5,
    body: capture_body_skel_t5,
    world_weapon: capture_world_weapon_skel_t5,
    xmodel: capture_xmodel_skel_t5,
    capture_impl: capture_model_skel_t5,
    call_impl: |stream, strings, geometry, name, materials| {
        capture_model_skel_t5(stream, strings, geometry, name, materials)
    }
}

fn capture_model_skel_t5(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    geometry: XModelGeometry,
    name: String,
    materials: Option<&MaterialCatalog>,
) -> Option<ModelSkel> {
    let surfaces = geometry.surfaces?;
    let captured_bones = capture_bones_from_stream(stream, strings, &geometry, 32)?;
    let pose = capture_pose_from_stream(
        stream,
        &geometry,
        1.0,
        [0; 6],
        &captured_bones.bone_name_strs,
        &captured_bones.bones,
        t5sz::XMODEL_QUAT,
        t5sz::XMODEL_TRANS_STRIDE,
    );

    let mut mesh = CapturedMesh::default();
    let mut surface_materials = Vec::with_capacity(geometry.surface_count);
    let mut surface_part_bits = Vec::with_capacity(geometry.surface_count);
    let mut surface_deformed = Vec::with_capacity(geometry.surface_count);
    let mut surface_vert_list_count = Vec::with_capacity(geometry.surface_count);

    for surface_index in 0..geometry.surface_count {
        let surface = surfaces.at(surface_index * 68);
        let vert_list_count = stream.u8_at(surface, 1).ok()? as usize;
        surface_deformed.push(Some(stream.u16_at(surface, 2).ok()? & 0x80 != 0));
        surface_vert_list_count.push(Some(vert_list_count as u32));
        let vertex_count = stream.u16_at(surface, 4).ok()? as usize;
        let tri_count = stream.u16_at(surface, 6).ok()? as usize;
        let vertices = resolve_offset_ptr(stream, surface, 32)?;
        let triangles = resolve_offset_ptr(stream, surface, 12)?;
        let mut part_bits = [0u32; 6];
        for (i, entry) in part_bits[..t5sz::XSURFACE_PART_BITS_WORDS]
            .iter_mut()
            .enumerate()
        {
            *entry = stream
                .u32_at(surface, t5sz::XSURFACE_PART_BITS_OFF + i * 4)
                .ok()?;
        }
        let surface_skins = decode_surface_skin_stream(
            stream,
            surface,
            vertex_count,
            vert_list_count,
            geometry.num_bones,
            [40, 16, 12],
            false,
            || {},
        )?;
        append_packed_surface(
            &mut mesh,
            stream,
            vertices,
            triangles,
            &surface_skins[..vertex_count],
            tri_count,
            32,
        )?;
        surface_part_bits.push(part_bits);
        surface_materials.push(geometry.material_handles.and_then(|handles| {
            materials?.material_index(asset_material::AssetPointerIdentity {
                block: handles.block,
                offset: handles.offset + (surface_index * 4) as u32,
            })
        }));
    }

    let bone_part_classification = read_part_classification(stream, &geometry)?;
    let (bone_collision, coll_surfs) = capture_collision_t5(stream, geometry).or_else(|| {
        diag::warn!(Zone, "T5 XModel {name}: malformed collision payload");
        None
    })?;
    let mut skel = build_captured_model_skel(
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
    skel.contents = Some(geometry.contents);
    skel.coll_lod = geometry.coll_lod;
    skel.coll_surfs = coll_surfs;
    skel.movement_brushes = capture_movement_brushes_t5(stream, geometry)?;
    skel.lod = Some(asset_model::ModelLodSelector {
        family: asset_core::FamilyId::new("t5"),
        lod_start: 0,
        num_lods: geometry.num_lods,
        lod_dist: geometry.lod_dist,
    });
    skel.lod_surf_span = geometry.lod_surf_span;
    Some(skel)
}

fn capture_movement_brushes_t5(
    stream: &ZoneStream<'_>,
    geometry: XModelGeometry,
) -> Option<Vec<xmodel_runtime::ModelMovementBrush>> {
    if geometry.collision_map_count == 0 {
        return Some(Vec::new());
    }
    let maps = geometry.collision_maps?;
    if stream.ptr_at(maps, 0).ok()? == ZonePtr::Null {
        return Some(Vec::new());
    }
    let list = resolve_offset_ptr(stream, maps, 0)?;
    let count = stream.u32_at(list, 0).ok()? as usize;
    if count == 0 {
        return Some(Vec::new());
    }
    let geoms = resolve_offset_ptr(stream, list, 4)?;
    let mut brushes = Vec::new();
    for i in 0..count {
        let geom = geoms.at(i * t5sz::PHYS_GEOM_INFO);
        if stream.ptr_at(geom, 0).ok()? == ZonePtr::Null {
            continue;
        }
        let brush = resolve_offset_ptr(stream, geom, 0)?;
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
            .u32_at(brush, t5sz::BRUSH_WRAPPER_NUMSIDES_OFF)
            .ok()? as usize;
        if side_count != 0 {
            let sides = resolve_offset_ptr(stream, brush, t5sz::BRUSH_WRAPPER_SIDES_OFF)?;
            for j in 0..side_count {
                let side = sides.at(j * t5sz::CBRUSH_SIDE);
                let plane = resolve_offset_ptr(stream, side, 0)?;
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
    stream: &ZoneStream<'_>,
    geometry: XModelGeometry,
) -> Option<(
    Vec<Option<BoneCollision>>,
    Vec<xmodel_runtime::CollSurfCollision>,
)> {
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
                let arr = resolve_offset_ptr(stream, row, 0)?;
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
