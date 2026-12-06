use asset_world::*;

pub fn capture_xmodel_collision(
    catalog: &mut XModelCollCatalog,
    stream: &ext_iw5_fastfile::ZoneStream<'_>,
    slot: ext_iw5_fastfile::Ptr,
    insert_slot: Option<ext_iw5_fastfile::Ptr>,
) {
    let Some(g) = stream.latest_xmodel() else {
        return;
    };
    let name = g
        .name
        .and_then(|p| stream.cstr(p).ok())
        .unwrap_or("")
        .to_owned();
    let surfs = match g.coll_surfs {
        Some(arr) => read_iw5_xmodel_coll_surfs(stream, arr, g.num_coll_surfs.max(0) as usize),
        None => Vec::new(),
    };
    catalog.insert_captured(
        asset_material::AssetPointerIdentity {
            block: slot.block,
            offset: slot.offset,
        },
        insert_slot.map(|p| asset_material::AssetPointerIdentity {
            block: p.block,
            offset: p.offset,
        }),
        name,
        clipmap_iw4::XModelColl {
            coll_lod: g.coll_lod,
            contents: g.contents,
            surfs,
        },
    );
}
pub fn attach_iw5_static_models(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    g: ext_iw5_fastfile::ClipMapGeometry,
    catalog: &XModelCollCatalog,
    out: &mut ClipCollision,
) {
    with_reader(s, |reader| {
        native_extract_static_models(reader, shared_geometry(g), catalog, out)
    });
    if out.static_models.len() != g.static_model_count {
        out.coverage = CollisionCoverage::Unvalidated;
    }
}

fn read_iw5_xmodel_coll_surfs(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    arr: ext_iw5_fastfile::Ptr,
    num: usize,
) -> Vec<clipmap_iw4::XModelCollSurf> {
    with_reader(s, |reader| native_read_xmodel_coll_surfs(reader, arr, num))
}

pub fn build_iw5_clip_collision(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    g: ext_iw5_fastfile::ClipMapGeometry,
) -> Result<ClipCollision, ClipCollisionError> {
    use ext_iw5_fastfile::size as iw5sz;

    let brushes_ptr = g.brushes.ok_or(ClipCollisionError::MissingTables)?;
    let bounds_ptr = g.brush_bounds.ok_or(ClipCollisionError::MissingTables)?;
    let contents_ptr = g.brush_contents.ok_or(ClipCollisionError::MissingTables)?;
    let sides_base = g.brush_sides;
    let materials = g.materials;

    let mut out = ClipCollision {
        brushes: Vec::with_capacity(g.brush_count),
        ..ClipCollision::default()
    };

    for i in 0..g.brush_count {
        let brush = brushes_ptr.at(i * s.layout(iw5sz::CBRUSH, 48));
        let bound = bounds_ptr.at(i * iw5sz::BOUNDS);
        let contents = s
            .u32_at(contents_ptr, i * 4)
            .map_err(|_| ClipCollisionError::Truncated)?;

        let mid = [
            s.f32_at(bound, 0)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 4)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 8)
                .map_err(|_| ClipCollisionError::Truncated)?,
        ];
        let half = [
            s.f32_at(bound, 12)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 16)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(bound, 20)
                .map_err(|_| ClipCollisionError::Truncated)?,
        ];
        let mins = [mid[0] - half[0], mid[1] - half[1], mid[2] - half[2]];
        let maxs = [mid[0] + half[0], mid[1] + half[1], mid[2] + half[2]];

        let mut planes = Vec::with_capacity(6);
        planes.push([1.0, 0.0, 0.0, maxs[0]]);
        planes.push([-1.0, 0.0, 0.0, -mins[0]]);
        planes.push([0.0, 1.0, 0.0, maxs[1]]);
        planes.push([0.0, -1.0, 0.0, -mins[1]]);
        planes.push([0.0, 0.0, 1.0, maxs[2]]);
        planes.push([0.0, 0.0, -1.0, -mins[2]]);

        let mut axial_mat = [0u16; 6];
        for (i, axial_mat_entry) in axial_mat[..6].iter_mut().enumerate() {
            (*axial_mat_entry) = s
                .u16_at(brush, s.layout(12, 24) + i * 2)
                .map_err(|_| ClipCollisionError::Truncated)?;
        }
        let mut plane_surface_flags = Vec::with_capacity(6);
        plane_surface_flags.extend_from_slice(&axial_plane_flags(axial_mat, |idx| {
            iw5_material_flags(s, materials, idx)
        }));

        let numsides = s
            .u16_at(brush, 0)
            .map_err(|_| ClipCollisionError::Truncated)? as usize;

        let glass_encoded = s
            .u16_at(brush, 2)
            .map_err(|_| ClipCollisionError::Truncated)?;
        if let (Some(sides_all), Some(first)) = (sides_base, iw5_side_first(s, brush, sides_base)?)
        {
            for j in 0..numsides {
                let side = sides_all.at((first + j) * s.layout(iw5sz::CBRUSH_SIDE, 16));
                if let Some(plane) = iw5_read_side_plane(s, side)? {
                    planes.push(plane);
                    let mat = s
                        .u16_at(side, s.layout(4, 8))
                        .map_err(|_| ClipCollisionError::Truncated)?
                        as usize;
                    plane_surface_flags.push(iw5_material_flags(s, materials, mat));
                }
            }
        }

        debug_assert_eq!(planes.len(), plane_surface_flags.len());
        out.brushes.push(ClipBrush {
            planes,
            contents,
            plane_surface_flags,
            glass_encoded,
        });
    }

    let geometry = shared_geometry(g);
    with_reader(s, |reader| {
        native_extract_bsp_tables(reader, geometry, &mut out)?;
        native_extract_mesh_tables(reader, geometry, &mut out)?;
        native_extract_cmodels(reader, geometry, &mut out)
    })?;
    gate_leafbrush_index_fits(out.leafbrushes.len())?;

    out.validate(crate::ID)?;
    Ok(out)
}

fn iw5_side_first(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    brush: ext_iw5_fastfile::Ptr,
    sides_all: Option<ext_iw5_fastfile::Ptr>,
) -> Result<Option<usize>, ClipCollisionError> {
    use ext_iw5_fastfile::ZonePtr;
    use ext_iw5_fastfile::size as iw5sz;

    let Some(sides_all) = sides_all else {
        return Ok(None);
    };
    match s
        .ptr_at(brush, s.layout(4, 8))
        .map_err(|_| ClipCollisionError::Truncated)?
    {
        ZonePtr::Offset(p) if p.block == sides_all.block && p.offset >= sides_all.offset => Ok(
            Some((p.offset - sides_all.offset) as usize / s.layout(iw5sz::CBRUSH_SIDE, 16)),
        ),
        _ => Ok(None),
    }
}

fn iw5_read_side_plane(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    side: ext_iw5_fastfile::Ptr,
) -> Result<Option<[f32; 4]>, ClipCollisionError> {
    with_reader(s, |reader| native_read_side_plane(reader, side))
}

fn iw5_material_flags(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    materials: Option<ext_iw5_fastfile::Ptr>,
    index: usize,
) -> u32 {
    use ext_iw5_fastfile::size as iw5sz;

    let Some(base) = materials else {
        return 0;
    };
    s.u32_at(
        base.at(index * s.layout(iw5sz::CLIP_MATERIAL, 16)),
        s.layout(4, 8),
    )
    .unwrap_or(0)
}

fn shared_geometry(g: ext_iw5_fastfile::ClipMapGeometry) -> fastfile_iw4::ClipMapGeometry {
    fastfile_iw4::ClipMapGeometry {
        static_models: g.static_models,
        static_model_count: g.static_model_count,
        material_count: g.material_count,
        node_count: g.node_count,
        leaf_count: g.leaf_count,
        cmodel_count: g.cmodel_count,
        vert_count: g.vert_count,
        tri_count: g.tri_count,
        materials: g.materials,
        nodes: g.nodes,
        leaves: g.leaves,
        leafbrush_nodes: g.leafbrush_nodes,
        verts: g.verts,
        tri_indices: g.tri_indices,
        tri_edge_is_walkable: g.tri_edge_is_walkable,
        collision_partitions: g.collision_partitions,
        partition_count: g.partition_count,
        collision_aabb_trees: g.collision_aabb_trees,
        aabb_tree_count: g.aabb_tree_count,
        cmodels: g.cmodels,
        leafbrushes: g.leafbrushes,
        leafbrush_count: g.leafbrush_count,
        ..Default::default()
    }
}

fn with_reader<T>(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    f: impl FnOnce(&NativeCollisionReader<'_>) -> T,
) -> T {
    f(&NativeCollisionReader {
        slice: &|p, off, len| s.slice_at(p, off, len).ok(),
        pointer: &|p, off| s.ptr_at(p, off).map_err(|_| ClipCollisionError::Truncated),
        alias: &|p| s.resolve_alias(p),
        string: &|p| s.cstr(p).ok(),
        wide: s.layout(4, 8) == 8,
        family: NativeCollisionFamily::Iw5,
        remap_flags: |flags| flags,
    })
}
