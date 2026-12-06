use asset_material::{AssetPointerIdentity, MaterialCatalog};
use asset_world::*;

use lighting_iw4::GFX_STATIC_MODEL_DRAW_INST_FLAGS;
pub fn build_iw5_static_model_instances(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    world: ext_iw5_fastfile::GfxWorldGeometry,
) -> Result<Vec<StaticModelInstance>, ModelMeshError> {
    let (Some(draw_insts), Some(_insts)) = (world.smodel_draw_insts, world.smodel_insts) else {
        return Err(ModelMeshError::MissingStaticModelInstances);
    };
    let draw_inst = stream.layout(ext_iw5_fastfile::size::GFX_STATIC_MODEL_DRAW_INST, 88);
    let model_off = stream.layout(0x34, 56);
    native_world::capture_static_models(
        world.smodel_count,
        0,
        |i, off| {
            stream
                .f32_at(draw_insts.at(i * draw_inst), off)
                .map_err(|_| ModelMeshError::MissingStaticModelInstances)
        },
        |i| {
            let inst = draw_insts.at(i * draw_inst);
            let err = |_| ModelMeshError::MissingStaticModelInstances;
            Ok(Some((
                AssetPointerIdentity {
                    block: inst.block,
                    offset: inst.offset + model_off as u32,
                },
                stream.u16_at(inst, stream.layout(0x38, 64)).map_err(err)?,
                stream
                    .u8_at(inst, stream.layout(0x3c, 68))
                    .map_err(|_| ModelMeshError::MissingStaticModelInstances)?,
                stream
                    .u8_at(inst, stream.layout(0x3d, 69))
                    .map_err(|_| ModelMeshError::MissingStaticModelInstances)?,
                stream
                    .u8_at(inst, stream.layout(GFX_STATIC_MODEL_DRAW_INST_FLAGS, 70))
                    .map_err(|_| ModelMeshError::MissingStaticModelInstances)?,
            )))
        },
    )
}

pub fn build_iw5_xmodel_mesh(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    geometry: ext_iw5_fastfile::XModelGeometry,
    materials: Option<&MaterialCatalog>,
) -> Result<ModelMesh, ModelMeshError> {
    use ext_iw5_fastfile::size as iw5sz;

    let name = geometry
        .name
        .map(|ptr| stream.cstr(ptr))
        .transpose()
        .map_err(|_| ModelMeshError::MissingName)?
        .ok_or(ModelMeshError::MissingName)?
        .to_owned();
    let surfaces = geometry.surfaces.ok_or(ModelMeshError::MissingSurfaces)?;

    let mut draws = Vec::with_capacity(geometry.surface_count);
    let mut total_vertices = 0usize;
    let mut total_triangles = 0usize;

    for surface_index in 0..geometry.surface_count {
        let surface = surfaces.at(surface_index * stream.layout(iw5sz::XSURFACE, 88));
        let vertex_count = stream
            .u16_at(surface, 2)
            .map_err(|_| ModelMeshError::MissingSurfaces)? as usize;
        let tri_count = stream
            .u16_at(surface, 4)
            .map_err(|_| ModelMeshError::MissingSurfaces)? as usize;
        let vertices = resolved_ptr_iw5(
            stream,
            surface,
            stream.layout(iw5sz::XSURFACE_VERTS0_OFF, 40),
        )?;
        let triangles = resolved_ptr_iw5(stream, surface, iw5sz::XSURFACE_TRI_INDICES_OFF)?;
        let xsurface_flags = stream
            .u8_at(surface, iw5sz::XSURFACE_FLAGS_OFF)
            .map_err(|_| ModelMeshError::MissingSurfaces)?;

        let (mesh, packed_vertices) = native_world::capture_packed_surface(
            surface_index,
            vertex_count,
            tri_count,
            |i, off| {
                stream
                    .u8_at(vertices.at(i * iw5sz::GFX_PACKED_VERTEX), off)
                    .map_err(|_| ModelMeshError::MissingSurfaces)
            },
            |i| {
                stream
                    .u16_at(triangles, i * 2)
                    .map_err(|_| ModelMeshError::MissingSurfaces)
            },
        )?;

        let material = geometry.material_handles.and_then(|handles| {
            let slot = AssetPointerIdentity {
                block: handles.block,
                offset: handles.offset + (surface_index * stream.pointer_bytes()) as u32,
            };
            materials?.material_index(slot).map(|i| i.get())
        });

        total_vertices += vertex_count;
        total_triangles += tri_count;
        draws.push(ModelSurfaceDraw {
            mesh,
            material,
            packed_vertices,
            xsurface_plus_1: Some(u8::from(
                xsurface_flags & iw5sz::XSURFACE_FLAG_DEFORMED != 0,
            )),
            xsurface_base_index: 0,
            xsurface_vert_offset: 0,
            collision: XSurfaceCollisionPayload::Unavailable {
                source_layout: "IW5 XSurface collision layout not retained",
            },
        });
    }

    Ok(ModelMesh {
        name,
        lod_surfaces: {
            let mut lods: [Vec<ModelSurfaceDraw>; 4] = Default::default();
            lods[0] = draws;
            lods
        },
        vertices: total_vertices,
        triangles: total_triangles,
        lod_smc: None,

        lod: None,
    })
}

fn resolved_ptr_iw5(
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    parent: ext_iw5_fastfile::Ptr,
    field: usize,
) -> Result<ext_iw5_fastfile::Ptr, ModelMeshError> {
    match stream
        .ptr_at(parent, field)
        .map_err(|_| ModelMeshError::MissingSurfaces)?
    {
        ext_iw5_fastfile::ZonePtr::Offset(ptr) => Ok(stream.resolve_alias(ptr)),
        _ => Err(ModelMeshError::MissingSurfaces),
    }
}
