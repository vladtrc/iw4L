use asset_world::*;

const T5_BRUSH: usize = 96;
const T5_BRUSH_MINS: usize = 0;
const T5_BRUSH_CONTENTS: usize = 12;
const T5_BRUSH_MAXS: usize = 16;
const T5_BRUSH_NUMSIDES: usize = 28;
const T5_BRUSH_SIDES: usize = 32;

const T5_BRUSH_AXIAL_SFLAGS: usize = 0x3c;
const T5_CBRUSH_SIDE: usize = 12;

const T5_CBRUSH_SIDE_SFLAGS: usize = 8;

pub fn treyarch_surface_flags(flags: u32) -> u32 {
    let mantle_on = flags & 0x0400_0000 != 0;
    let mantle_over = flags & 0x0800_0000 != 0;
    (flags & !0x1e00_0000)
        | if mantle_on { 0x0200_0000 } else { 0 }
        | if mantle_over { 0x0400_0000 } else { 0 }
}

pub fn build_t5_clip_collision(
    s: &ext_t5_fastfile::ZoneStream<'_>,
    g: ext_t5_fastfile::ClipMapGeometry,
) -> Result<ClipCollision, ClipCollisionError> {
    let brushes_ptr = g.brushes.ok_or(ClipCollisionError::MissingTables)?;
    let mut out = ClipCollision {
        brushes: Vec::with_capacity(g.brush_count),
        ..ClipCollision::default()
    };

    for i in 0..g.brush_count {
        let brush = brushes_ptr.at(i * T5_BRUSH);
        let mins = [
            s.f32_at(brush, T5_BRUSH_MINS)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(brush, T5_BRUSH_MINS + 4)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(brush, T5_BRUSH_MINS + 8)
                .map_err(|_| ClipCollisionError::Truncated)?,
        ];
        let maxs = [
            s.f32_at(brush, T5_BRUSH_MAXS)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(brush, T5_BRUSH_MAXS + 4)
                .map_err(|_| ClipCollisionError::Truncated)?,
            s.f32_at(brush, T5_BRUSH_MAXS + 8)
                .map_err(|_| ClipCollisionError::Truncated)?,
        ];
        let contents = s
            .u32_at(brush, T5_BRUSH_CONTENTS)
            .map_err(|_| ClipCollisionError::Truncated)?;

        let mut planes = Vec::with_capacity(6);
        planes.push([1.0, 0.0, 0.0, maxs[0]]);
        planes.push([-1.0, 0.0, 0.0, -mins[0]]);
        planes.push([0.0, 1.0, 0.0, maxs[1]]);
        planes.push([0.0, -1.0, 0.0, -mins[1]]);
        planes.push([0.0, 0.0, 1.0, maxs[2]]);
        planes.push([0.0, 0.0, -1.0, -mins[2]]);

        let mut axial_sflags = [0u32; 6];
        for (i, slot) in axial_sflags.iter_mut().enumerate() {
            *slot = s
                .u32_at(brush, T5_BRUSH_AXIAL_SFLAGS + i * 4)
                .map_err(|_| ClipCollisionError::Truncated)?;
        }
        let mut plane_surface_flags = Vec::with_capacity(6);
        plane_surface_flags.extend_from_slice(&t5_axial_plane_flags(
            axial_sflags.map(treyarch_surface_flags),
        ));

        let numsides = s
            .u32_at(brush, T5_BRUSH_NUMSIDES)
            .map_err(|_| ClipCollisionError::Truncated)? as usize;
        if let Ok(ext_t5_fastfile::ZonePtr::Offset(sides)) = s.ptr_at(brush, T5_BRUSH_SIDES) {
            for j in 0..numsides {
                let side = sides.at(j * T5_CBRUSH_SIDE);
                if let Some(plane) = read_t5_side_plane(s, side)? {
                    planes.push(plane);
                    plane_surface_flags.push(treyarch_surface_flags(
                        s.u32_at(side, T5_CBRUSH_SIDE_SFLAGS)
                            .map_err(|_| ClipCollisionError::Truncated)?,
                    ));
                }
            }
        }

        debug_assert_eq!(planes.len(), plane_surface_flags.len());
        out.brushes.push(ClipBrush {
            planes,
            contents,
            plane_surface_flags,

            glass_encoded: 0,
        });
    }

    let geometry = shared_geometry(g);
    with_reader(s, |reader| {
        native_extract_mesh_tables(reader, geometry, &mut out)?;
        native_extract_bsp_tables(reader, geometry, &mut out)?;
        native_extract_cmodels(reader, geometry, &mut out)
    })?;

    out.validate(crate::ID)?;
    Ok(out)
}

fn t5_axial_plane_flags(axial_sflags: [u32; 6]) -> [u32; 6] {
    [
        axial_sflags[3],
        axial_sflags[0],
        axial_sflags[4],
        axial_sflags[1],
        axial_sflags[5],
        axial_sflags[2],
    ]
}

fn read_t5_side_plane(
    s: &ext_t5_fastfile::ZoneStream<'_>,
    side: ext_t5_fastfile::Ptr,
) -> Result<Option<[f32; 4]>, ClipCollisionError> {
    with_reader(s, |reader| native_read_side_plane(reader, side))
}

fn shared_geometry(g: ext_t5_fastfile::ClipMapGeometry) -> fastfile_iw4::ClipMapGeometry {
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
        ..Default::default()
    }
}

fn with_reader<T>(
    s: &ext_t5_fastfile::ZoneStream<'_>,
    f: impl FnOnce(&NativeCollisionReader<'_>) -> T,
) -> T {
    f(&NativeCollisionReader {
        slice: &|p, off, len| s.slice_at(p, off, len).ok(),
        pointer: &|p, off| {
            use ext_t5_fastfile::ZonePtr;
            Ok(
                match s
                    .ptr_at(p, off)
                    .map_err(|_| ClipCollisionError::Truncated)?
                {
                    ZonePtr::Offset(p) => fastfile_iw4::ZonePtr::Offset(p),
                    ZonePtr::Following => fastfile_iw4::ZonePtr::Following,
                    ZonePtr::Insert => fastfile_iw4::ZonePtr::Insert,
                    ZonePtr::Null => fastfile_iw4::ZonePtr::Null,
                },
            )
        },
        alias: &|p| s.resolve_alias(p),
        string: &|p| s.cstr(p).ok(),
        wide: false,
        family: NativeCollisionFamily::T5,
        remap_flags: treyarch_surface_flags,
    })
}
