use dpvs_iw4::{AABB_NODE_STRIDE, Bounds, SurfRange};
use ext_t5_fastfile::size as t5_sz;
use ext_t5_fastfile::{GfxWorldGeometry, ZonePtr, ZoneStream};
use fastfile_iw4::Ptr as Iw4Ptr;
use wgpu_types::TextureFormat;

use asset_material::MaterialCatalog;
use asset_world::native_world;
use asset_world::world_draw::{
    CameraRangeKind, CameraSurfRange, CameraSurfRanges, DpvsWorldData, OwnedPortal, WorldDraw,
    WorldLightmap, WorldLightmapGap, WorldPrimaryLight, WorldReflectionProbe,
};
use asset_world::world_mesh::WorldMeshError;

const D3DFMT_R5G6B5: u32 = 23;

const FOURCC_DXT1: u32 = u32::from_le_bytes(*b"DXT1");

const GFX_SURFACE: usize = 80;

const VERTEX_LAYER_DATA_OFF: usize = 12;
const FIRST_VERTEX_OFF: usize = 28;
const VERTEX_COUNT_OFF: usize = 32;
const TRI_COUNT_OFF: usize = 34;
const BASE_INDEX_OFF: usize = 36;
const MATERIAL_OFF: usize = 0x30;
const LIGHTMAP_INDEX_OFF: usize = 0x34;
const REFLECTION_PROBE_OFF: usize = 0x35;
const PRIMARY_LIGHT_OFF: usize = 0x36;
const SURFACE_FLAGS_OFF: usize = 0x37;

const T5_GFX_CELL: usize = 56;
const T5_GFX_AABB_TREE: usize = 40;
const T5_GFX_PORTAL: usize = 68;
const T5_CELL_AABB_COUNT: usize = 0x18;
const T5_CELL_AABB_TREES: usize = 0x1c;
const T5_CELL_PORTAL_COUNT: usize = 0x20;
const T5_CELL_PORTALS: usize = 0x24;
const T5_CELL_PROBE_COUNT: usize = 0x30;
const T5_CELL_PROBES: usize = 0x34;

const T5_SURFACE_BOUNDS: usize = 0x38;

const T5_SMODEL_INST_BOUNDS: usize = 0;
const T5_AABB_CHILD_COUNT: usize = 24;
const T5_AABB_SURFACE_COUNT: usize = 26;
const T5_AABB_SMODEL_COUNT: usize = 0x1e;
const T5_AABB_SMODEL_INDEXES: usize = 0x20;
const T5_AABB_CHILDREN_OFFSET: usize = 0x24;
const T5_PORTAL_PLANE: usize = 12;
const T5_PORTAL_CELL: usize = 0x20;
const T5_PORTAL_VERTS: usize = 0x24;
const T5_PORTAL_VERT_COUNT: usize = 0x28;

const T5_PORTAL_HULL_AXIS: usize = 0x2c;

const T5_COM_PRIMARY_LIGHT: usize = t5_sz::COM_PRIMARY_LIGHT;
const T5_LIGHT_COLOR: usize = 8;
const T5_LIGHT_DIR: usize = 20;
const T5_LIGHT_ORIGIN: usize = 32;
const T5_LIGHT_RADIUS: usize = 44;
const T5_LIGHT_COS_OUTER: usize = 48;
const T5_LIGHT_COS_INNER: usize = 52;

const T5_GFX_REFLECTION_PROBE: usize = 24;
const T5_PROBE_IMAGE: usize = 12;

fn iw4_ptr(p: ext_t5_fastfile::Ptr) -> Iw4Ptr {
    Iw4Ptr {
        block: p.block,
        offset: p.offset,
    }
}

pub fn build_t5_world_draw(
    s: &ZoneStream<'_>,
    geometry: GfxWorldGeometry,
    mut materials: MaterialCatalog,
) -> Result<(WorldDraw, MaterialCatalog), WorldMeshError> {
    let Some(vertices) = geometry.vertices else {
        return Err(WorldMeshError::NoGeometry);
    };
    let Some(indices) = geometry.indices else {
        return Err(WorldMeshError::NoGeometry);
    };
    let Some(surfaces) = geometry.surfaces else {
        return Err(WorldMeshError::NoGeometry);
    };

    if let Some(table) = geometry.terrain_scorch_images {
        let images: [Option<usize>; 31] =
            std::array::from_fn(|index| materials.image_index(iw4_ptr(table.at(index * 4))));
        let white = materials
            .image_index_by_key(crate::ID, "$white")
            .unwrap_or_else(|| {
                let index = materials.images.len();
                materials.images.push(asset_material::AuthoredImage {
                    namespace: crate::ID,
                    name: asset_material::AssetRef::decode("$white"),
                    map_type: 3,
                    semantic: 2,
                    category: 1,
                    use_srgb_reads: false,
                    width: 1,
                    height: 1,
                    depth: 1,
                    level_count: 1,
                    format: 21,
                    payload: std::sync::Arc::new(vec![255; 4]),
                    decoded: None,
                    common_owned: false,
                    decoded_variant: None,
                    decoded_by: None,
                    pending_decode: None,
                });
                index
            });
        for material in &mut materials.materials {
            let Some(types) = material.layered_surface_types else {
                continue;
            };
            for layer in 0..((types >> 29) as usize).min(4) {
                let surface = ((types >> (layer * 6)) & 0x3f) as usize;
                let image = images
                    .get(surface)
                    .copied()
                    .flatten()
                    .or(images[0])
                    .or(Some(white));
                material
                    .textures
                    .push(asset_material::MaterialTextureBinding {
                        name_hash: crate::material::t5_code_remap::terrain_scorch_binding_hash(
                            layer,
                        ),
                        name_start: b'i',
                        name_end: b'0' + layer as u8,
                        sampler_state: 0x62,
                        semantic: 2,
                        image,
                    });
            }
        }
    }

    let native_vertices = native_world::capture_vertices(
        geometry.vertex_count,
        |row, off| s.u8_at(vertices.at(row), off).map_err(no_geometry),
        |row, off| s.u32_at(vertices.at(row), off).map_err(no_geometry),
        |row, off| s.f32_at(vertices.at(row), off).map_err(no_geometry),
    )?;

    let vertex_layer = match (geometry.vertex_layer, geometry.vertex_layer_size) {
        (Some(ptr), n) if n > 0 => s.slice_at(ptr, 0, n).map_err(no_geometry)?.to_vec(),
        _ => Vec::new(),
    };

    let mut native_surfaces = native_world::capture_surfaces(
        geometry.surface_count,
        geometry.vertex_count,
        geometry.index_count,
        geometry.lightmap_count,
        native_world::NativeSurfaceLayout {
            stride: GFX_SURFACE,
            vertex_layer: VERTEX_LAYER_DATA_OFF,
            first_vertex: FIRST_VERTEX_OFF,
            vertex_count: VERTEX_COUNT_OFF,
            tri_count: TRI_COUNT_OFF,
            base_index: BASE_INDEX_OFF,
            material: MATERIAL_OFF,
            lightmap: LIGHTMAP_INDEX_OFF,
            reflection_probe: REFLECTION_PROBE_OFF,
            primary_light: PRIMARY_LIGHT_OFF,
            flags: SURFACE_FLAGS_OFF,
        },
        native_world::NativeSurfacePolicy::T5 {
            skip_sky: geometry.sky_box_model.is_some(),
        },
        &materials,
        |row, off| iw4_ptr(surfaces.at(row).at(off)),
        |row, off| s.i32_at(surfaces.at(row), off).map_err(no_geometry),
        |row, off| s.u8_at(surfaces.at(row), off).map_err(no_geometry),
        |row, off| s.u16_at(surfaces.at(row), off).map_err(no_geometry),
        |row, off| s.u32_at(surfaces.at(row), off).map_err(no_geometry),
        |off| s.u16_at(indices, off).map_err(no_geometry),
    )?;

    let stats = native_surfaces.stats(&native_vertices, geometry.bounds);

    let lightmap = if geometry.lightmap_count == 0 {
        Err(WorldLightmapGap::Missing)
    } else if geometry.lightmap_count > geometry.lightmaps.len() {
        Err(WorldLightmapGap::MultiplePages(geometry.lightmap_count))
    } else {
        geometry
            .lightmaps
            .iter()
            .take(geometry.lightmap_count)
            .map(|page| decode_t5_lightmap(s, *page).map(Some))
            .collect::<Result<Vec<_>, _>>()
    };
    let surface_lightmapped = native_surfaces.lightmapped(&lightmap);
    let batches = native_surfaces.batches(&native_vertices, &surface_lightmapped);

    let mut dpvs = extract_t5_dpvs(s, geometry)?;
    if let Some(ptr) = geometry.sky_start_surfs {
        dpvs.sky_start_surfs = (0..geometry.sky_surf_count)
            .map(|i| s.u32_at(ptr, i * 4).map_err(no_geometry))
            .collect::<Result<Vec<_>, _>>()?;
    }
    let primary_lights = extract_t5_primary_lights(s, geometry.sun_primary_light_index)?;
    let reflection_probes = extract_t5_reflection_probes(s, geometry, &materials)?;

    let mut expanded =
        vec![0u8; geometry.vertex_count * crate::material::vertex_layout::WORLD_LAYER_HOST_STRIDE];
    let mut spans = std::collections::BTreeSet::new();
    let mut owners = vec![None; geometry.vertex_count];
    for i in 0..geometry.surface_count {
        let Some(material) =
            native_surfaces.surface_materials[i].and_then(|id| materials.materials.get(id))
        else {
            continue;
        };
        let Some(set) = materials.technique_set_facts().iter().find(|set| {
            set.namespace == material.namespace && set.name.same_name(&material.technique_set)
        }) else {
            continue;
        };
        let vertex_type = usize::from(set.world_vert_format) + 2;
        let stride = *ext_t5_fastfile::vertex_decl::LAYER_DATA_STRIDE
            .get(vertex_type)
            .ok_or(WorldMeshError::NoGeometry)? as usize;
        if stride == 0 {
            continue;
        }
        let first = native_surfaces.surface_first_vertex[i] as usize;
        let count = native_surfaces.surface_vertex_count[i] as usize;
        let offset =
            usize::try_from(native_surfaces.surface_vertex_layer[i]).map_err(no_geometry)?;
        if !spans.insert((first, count, offset, stride)) {
            continue;
        }
        for local in 0..count {
            let vertex = first + local;
            let src = offset + local * stride;
            let bytes = vertex_layer
                .get(src..src + stride)
                .ok_or(WorldMeshError::NoGeometry)?;
            let dst = vertex * crate::material::vertex_layout::WORLD_LAYER_HOST_STRIDE;
            let slot = expanded
                .get_mut(dst..dst + stride)
                .ok_or(WorldMeshError::NoGeometry)?;
            if owners[vertex].is_some_and(|owner| owner != (src, stride)) && slot != bytes {
                return Err(WorldMeshError::ConflictingVertexLayer { vertex });
            }
            owners[vertex] = Some((src, stride));
            slot.copy_from_slice(bytes);
        }
    }
    let vertex_layer = expanded;

    let t5_sun_light = geometry
        .sun_light
        .map(|p| {
            let read = |off| s.f32_at(p, off).map_err(no_geometry);
            Ok::<_, WorldMeshError>(asset_world::world_draw::WorldSunLight {
                direction: [read(16)?, read(20)?, read(24)?],
                diffuse: [read(76)?, read(80)?, read(84)?, read(88)?],
                specular: [read(92)?, read(96)?, read(100)?, read(104)?],
            })
        })
        .transpose()?;

    Ok((
        native_world::assemble_draw(
            crate::ID,
            native_vertices,
            native_surfaces,
            stats,
            vertex_layer,
            lightmap,
            surface_lightmapped,
            batches,
            dpvs,
            native_world::NativeWorldLighting {
                primary_lights,
                light_defs: s
                    .light_defs()
                    .iter()
                    .filter_map(|def| {
                        Some(asset_world::world_draw::CapturedLightDef {
                            namespace: crate::ID,
                            name: asset_core::AssetRef::decode(s.cstr(def.name?).ok()?),
                            attenuation_image_name: def
                                .attenuation_image_name
                                .and_then(|p| s.cstr(p).ok())
                                .map(str::to_owned),
                            attenuation_width: def.attenuation_width,
                            attenuation_sampler: def.attenuation_sampler,
                            lmap_lookup_start: def.lmap_lookup_start,
                        })
                    })
                    .collect(),
                sun_primary_light_count: geometry.sun_primary_light_index as u32,
                reflection_probes,
                t5_sun_light,
                sky_dynamic_intensity: geometry
                    .sky_dynamic_intensity_bits
                    .map(|v| v.map(f32::from_bits))
                    .filter(|v| v.iter().all(|f| f.is_finite())),
                t5_sun_parse_exposure: geometry
                    .sun_parse_exposure_bits
                    .map(f32::from_bits)
                    .filter(|v| v.is_finite()),
                t5_tree_scatter_intensity: geometry
                    .sun_parse_tree_scatter_intensity_bits
                    .map(f32::from_bits)
                    .filter(|v| v.is_finite()),
                t5_tree_scatter_amount: geometry
                    .sun_parse_tree_scatter_amount_bits
                    .map(f32::from_bits)
                    .filter(|v| v.is_finite()),
                t5_exposure_volume_count: geometry.exposure_volume_count as u32,
                ..Default::default()
            },
        ),
        materials,
    ))
}

fn read_t5_mins_maxs(
    s: &ZoneStream<'_>,
    p: ext_t5_fastfile::Ptr,
) -> Result<Bounds, WorldMeshError> {
    Ok(Bounds::from_mins_maxs(
        native_world::read_vec3(|off| s.f32_at(p, off).map_err(no_geometry))?,
        native_world::read_vec3(|off| s.f32_at(p, 12 + off).map_err(no_geometry))?,
    ))
}

fn read_t5_aabb_bounds(
    s: &ZoneStream<'_>,
    p: ext_t5_fastfile::Ptr,
) -> Result<Bounds, WorldMeshError> {
    let mut empty = true;
    for offset in [
        T5_AABB_CHILD_COUNT,
        T5_AABB_SURFACE_COUNT,
        T5_AABB_SMODEL_COUNT,
    ] {
        empty &= s.u16_at(p, offset).map_err(no_geometry)? == 0;
    }
    for axis in 0..3 {
        empty &= s.f32_at(p, axis * 4).map_err(no_geometry)? == f32::MAX;
        empty &= s.f32_at(p, 12 + axis * 4).map_err(no_geometry)? == -f32::MAX;
    }
    if empty {
        Ok(Bounds::CLEARED)
    } else {
        read_t5_mins_maxs(s, p)
    }
}

fn extract_t5_dpvs(
    s: &ZoneStream<'_>,
    g: GfxWorldGeometry,
) -> Result<DpvsWorldData, WorldMeshError> {
    let mut out = DpvsWorldData::new(CameraSurfRanges::new(
        CameraSurfRange {
            kind: CameraRangeKind::LitOpaque,
            begin: g.lit_surfs_begin,
            end: g.lit_surfs_end,
        },
        vec![
            CameraSurfRange {
                kind: CameraRangeKind::Decal,
                begin: g.decal_surfs_begin,
                end: g.decal_surfs_end,
            },
            CameraSurfRange {
                kind: CameraRangeKind::Emissive,
                begin: g.emissive_surfs_begin,
                end: g.emissive_surfs_end,
            },
        ],
    ));
    out.cell_count = g.cell_count;
    out.lit_opaque_begin = g.lit_surfs_begin;
    out.lit_opaque_end = g.lit_surfs_end;
    out.emissive_surfs_begin = g.emissive_surfs_begin;
    out.emissive_surfs_end = g.emissive_surfs_end;

    out.static_surface_count = g.static_surface_count;
    out.static_surface_count_no_decal = 0;

    native_world::capture_bsp(
        &mut out,
        g.planes,
        g.nodes,
        g.plane_count,
        g.node_count,
        |ptr, row, off| s.f32_at(ptr.at(row), off).map_err(no_geometry),
        |ptr, row, off| s.u8_at(ptr.at(row), off).map_err(no_geometry),
        |ptr, off| s.u16_at(ptr, off).map_err(no_geometry),
    )?;
    if let Some(sorted_ptr) = g.sorted_surf_index {
        native_world::capture_sorted_surfaces(&mut out, g.static_surface_count, |off| {
            s.u16_at(sorted_ptr, off).map_err(no_geometry)
        })?;
    }

    if let Some(surfaces_ptr) = g.surfaces {
        out.surface_bounds.reserve(g.surface_count);
        for i in 0..g.surface_count {
            let surf = surfaces_ptr.at(i * GFX_SURFACE + T5_SURFACE_BOUNDS);
            out.surface_bounds.push(read_t5_mins_maxs(s, surf)?);
        }
    }
    if let Some(insts_ptr) = g.smodel_insts {
        out.smodel_bounds.reserve(g.smodel_count);
        for i in 0..g.smodel_count {
            let inst = insts_ptr.at(i * t5_sz::GFX_STATIC_MODEL_INST + T5_SMODEL_INST_BOUNDS);
            out.smodel_bounds.push(read_t5_mins_maxs(s, inst)?);
        }
    }

    out.cell_roots = vec![SurfRange::default(); g.cell_count];
    out.aabb_trees = vec![Vec::new(); g.cell_count];
    out.aabb_smodel_indices = vec![Vec::new(); g.cell_count];
    out.portals_per_cell = Vec::with_capacity(g.cell_count);
    out.cell_reflection_probes = Vec::with_capacity(g.cell_count);

    let Some(cells_ptr) = g.cells else {
        return out.checked();
    };

    for i in 0..g.cell_count {
        let cell = cells_ptr.at(i * T5_GFX_CELL);
        let aabb_count = s
            .i32_at(cell, T5_CELL_AABB_COUNT)
            .map_err(no_geometry)?
            .max(0) as usize;
        let portal_count = s
            .i32_at(cell, T5_CELL_PORTAL_COUNT)
            .map_err(no_geometry)?
            .max(0) as usize;

        if aabb_count > 0
            && let ZonePtr::Offset(tree) =
                s.ptr_at(cell, T5_CELL_AABB_TREES).map_err(no_geometry)?
        {
            native_world::capture_aabb_tree(
                &mut out,
                i,
                aabb_count,
                T5_GFX_AABB_TREE,
                T5_AABB_SMODEL_COUNT,
                true,
                |row, off| s.u16_at(tree.at(row), off).map_err(no_geometry),
                |row| {
                    Ok(
                        match s
                            .ptr_at(tree.at(row), T5_AABB_SMODEL_INDEXES)
                            .map_err(no_geometry)?
                        {
                            ZonePtr::Offset(indices) => Some(indices),
                            _ => None,
                        },
                    )
                },
                |indices, off| s.u16_at(indices, off).map_err(no_geometry),
                |row| read_t5_aabb_bounds(s, tree.at(row)),
                |row| {
                    let offset = s
                        .i32_at(tree.at(row), T5_AABB_CHILDREN_OFFSET)
                        .map_err(no_geometry)?;
                    Ok(if offset > 0 {
                        ((offset as usize) / T5_GFX_AABB_TREE * AABB_NODE_STRIDE) as i32
                    } else {
                        offset
                    })
                },
            )?;
        }

        let mut cell_portals = Vec::with_capacity(portal_count);
        if portal_count > 0
            && let ZonePtr::Offset(arr) = s.ptr_at(cell, T5_CELL_PORTALS).map_err(no_geometry)?
        {
            for j in 0..portal_count {
                let portal = arr.at(j * T5_GFX_PORTAL);
                let plane = native_world::read_vec4(|off| {
                    s.f32_at(portal, T5_PORTAL_PLANE + off).map_err(no_geometry)
                })?;
                let neighbor = match s.ptr_at(portal, T5_PORTAL_CELL).map_err(no_geometry)? {
                    ZonePtr::Offset(neighbor_cell)
                        if neighbor_cell.block == cells_ptr.block
                            && neighbor_cell.offset >= cells_ptr.offset =>
                    {
                        let delta = (neighbor_cell.offset - cells_ptr.offset) as usize;
                        if delta.is_multiple_of(T5_GFX_CELL) {
                            (delta / T5_GFX_CELL) as u16
                        } else {
                            u16::MAX
                        }
                    }
                    _ => u16::MAX,
                };
                let vertex_count =
                    s.u8_at(portal, T5_PORTAL_VERT_COUNT).map_err(no_geometry)? as usize;
                let vert_start = out.portal_verts.len();
                if let ZonePtr::Offset(verts) =
                    s.ptr_at(portal, T5_PORTAL_VERTS).map_err(no_geometry)?
                {
                    native_world::append_portal_vertices(
                        &mut out.portal_verts,
                        vertex_count,
                        |row, off| s.f32_at(verts.at(row), off).map_err(no_geometry),
                    )?;
                }
                let hull_axis = native_world::read_hull_axis(|off| {
                    s.f32_at(portal, T5_PORTAL_HULL_AXIS + off)
                        .map_err(no_geometry)
                })?;
                cell_portals.push(OwnedPortal {
                    plane,
                    neighbor,
                    vert_start,
                    vert_count: out.portal_verts.len() - vert_start,
                    hull_axis: Some(hull_axis),
                });
            }
        }
        out.portals_per_cell.push(cell_portals);
        let probe_count = s.u8_at(cell, T5_CELL_PROBE_COUNT).map_err(no_geometry)? as usize;
        let mut probes = Vec::with_capacity(probe_count);
        if let ZonePtr::Offset(arr) = s.ptr_at(cell, T5_CELL_PROBES).map_err(no_geometry)? {
            for k in 0..probe_count {
                probes.push(s.u8_at(arr, k).map_err(no_geometry)?);
            }
        }
        out.cell_reflection_probes.push(probes);
    }

    out.checked()
}

fn extract_t5_primary_lights(
    s: &ZoneStream<'_>,
    sun_primary_light_index: usize,
) -> Result<Vec<WorldPrimaryLight>, WorldMeshError> {
    let Some(world) = s.com_world() else {
        return Ok(Vec::new());
    };
    let Some(lights) = world.primary_lights else {
        return Ok(Vec::new());
    };
    let mut output = Vec::with_capacity(world.primary_light_count);
    for index in 0..world.primary_light_count {
        let light = lights.at(index * T5_COM_PRIMARY_LIGHT);
        let mut captured = native_world::capture_primary_light(
            index != 0 && index <= sun_primary_light_index,
            [
                T5_LIGHT_COLOR,
                T5_LIGHT_DIR,
                T5_LIGHT_ORIGIN,
                T5_LIGHT_RADIUS,
                T5_LIGHT_COS_OUTER,
                T5_LIGHT_COS_INNER,
            ],
            |off| s.u8_at(light, off).map_err(no_geometry),
            |off| s.f32_at(light, off).map_err(no_geometry),
            || t5_def_name(s, light),
        )?;
        captured.t5_attenuation = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_ATTENUATION_OFF);
        captured.t5_falloff = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_FALLOFF_OFF);
        captured.t5_a_ab_b = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_A_AB_B_OFF);
        captured.t5_angle = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_ANGLE_OFF);
        captured.t5_cookie0 = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_COOKIE0_OFF);
        captured.t5_cookie1 = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_COOKIE1_OFF);
        captured.t5_cookie2 = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_COOKIE2_OFF);
        captured.t5_diffuse_color = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_DIFFUSE_COLOR_OFF);
        captured.t5_specular_color = t5_vec4(s, light, t5_sz::COM_PRIMARY_LIGHT_SPECULAR_COLOR_OFF);
        output.push(captured);
    }
    Ok(output)
}

fn t5_vec4(s: &ZoneStream<'_>, light: ext_t5_fastfile::Ptr, off: usize) -> Option<[f32; 4]> {
    Some([
        s.f32_at(light, off).ok()?,
        s.f32_at(light, off + 4).ok()?,
        s.f32_at(light, off + 8).ok()?,
        s.f32_at(light, off + 12).ok()?,
    ])
}

fn t5_def_name(s: &ZoneStream<'_>, light: ext_t5_fastfile::Ptr) -> Option<String> {
    let ZonePtr::Offset(name) = s
        .ptr_at(light, t5_sz::COM_PRIMARY_LIGHT_DEF_NAME_OFF)
        .ok()?
    else {
        return None;
    };
    s.cstr(name).ok().map(str::to_owned)
}

fn extract_t5_reflection_probes(
    s: &ZoneStream<'_>,
    geometry: GfxWorldGeometry,
    materials: &MaterialCatalog,
) -> Result<Vec<WorldReflectionProbe>, WorldMeshError> {
    let Some(probes) = geometry.reflection_probes else {
        return Ok(Vec::new());
    };
    native_world::capture_reflection_probes(
        geometry.reflection_probe_count,
        |i| {
            materials.image_index(iw4_ptr(
                probes.at(i * T5_GFX_REFLECTION_PROBE).at(T5_PROBE_IMAGE),
            ))
        },
        |i, off| {
            s.f32_at(probes.at(i * T5_GFX_REFLECTION_PROBE), off)
                .map_err(no_geometry)
        },
    )
}

fn t5_lightmap_flat() -> Option<(u8, u8)> {
    let raw = std::env::var("IW4L_T5_LIGHTMAP_FLAT").ok()?;
    let mut parts = raw.split(',');
    let primary = parts.next().and_then(|v| v.parse().ok()).unwrap_or(8u8);
    let secondary = parts.next().and_then(|v| v.parse().ok()).unwrap_or(128u8);
    Some((primary, secondary))
}

fn decode_t5_lightmap(
    s: &ZoneStream<'_>,
    page: ext_t5_fastfile::GfxLightmapImages,
) -> Result<WorldLightmap, WorldLightmapGap> {
    let secondary = page.secondary.ok_or(WorldLightmapGap::MissingSecondary)?;
    let primary = page.primary.ok_or(WorldLightmapGap::MissingPrimary)?;

    if secondary.format != D3DFMT_R5G6B5 {
        return Err(WorldLightmapGap::UnsupportedSecondaryFormat(
            secondary.format,
        ));
    }
    if secondary.width == 0
        || secondary.height < 2
        || secondary.height % 2 != 0
        || secondary.depth != 1
    {
        return Err(WorldLightmapGap::InvalidDimensions {
            width: secondary.width,
            height: secondary.height,
            depth: secondary.depth,
        });
    }
    let page_height = usize::from(secondary.height / 2);
    let row_pixels = usize::from(secondary.width);
    let needed = row_pixels * usize::from(secondary.height) * 2;
    if secondary.source_len < needed {
        return Err(WorldLightmapGap::Truncated {
            needed,
            have: secondary.source_len,
        });
    }
    let source = s
        .source_slice(secondary.source_offset, secondary.source_len)
        .map_err(|_| WorldLightmapGap::Truncated {
            needed,
            have: secondary.source_len,
        })?;
    let (mut ambient_rgba, mut directional_rgba) =
        r5g6b5_page_payloads(source, row_pixels, page_height)?;

    if let Some((_, secondary_flat)) = t5_lightmap_flat() {
        for (index, byte) in ambient_rgba
            .iter_mut()
            .chain(directional_rgba.iter_mut())
            .enumerate()
        {
            *byte = if index % 4 == 3 { 255 } else { secondary_flat };
        }
    }

    let (secondary_image, ambient_image, directional_image) =
        native_world::secondary_lightmap_textures(
            secondary.width,
            secondary.height,
            ambient_rgba,
            directional_rgba,
        );
    let ambient_source_name = secondary
        .name
        .and_then(|name| s.cstr(name).ok())
        .unwrap_or("<unnamed lightmap secondary>")
        .to_owned();

    if primary.format != FOURCC_DXT1 {
        return Err(WorldLightmapGap::UnsupportedPrimaryFormat(primary.format));
    }
    let (primary_size, secondary_size) = native_world::lightmap_sizes(
        primary.width,
        primary.height,
        primary.depth,
        secondary.width,
        page_height,
    )?;
    let dxt_needed =
        usize::from(primary.width).div_ceil(4) * usize::from(primary.height).div_ceil(4) * 8;
    if primary.source_len < dxt_needed {
        return Err(WorldLightmapGap::Truncated {
            needed: dxt_needed,
            have: primary.source_len,
        });
    }
    let dxt = s
        .source_slice(primary.source_offset, primary.source_len)
        .map_err(|_| WorldLightmapGap::Truncated {
            needed: dxt_needed,
            have: primary.source_len,
        })?;
    let mut rgba = decode_bc1_level(dxt, primary.width.into(), primary.height.into())
        .map_err(|_| WorldLightmapGap::UnsupportedPrimaryFormat(primary.format))?;
    if let Some((primary_flat, _)) = t5_lightmap_flat() {
        for (index, byte) in rgba.iter_mut().enumerate() {
            *byte = if index % 4 == 3 { 255 } else { primary_flat };
        }
    }

    let primary_image = native_world::lightmap_texture(
        u32::from(primary.width),
        u32::from(primary.height),
        TextureFormat::Rgba8Unorm,
        rgba.clone(),
    );

    let luma: Vec<u8> = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .map(|px| {
            ((u16::from(px[0]) * 77 + u16::from(px[1]) * 150 + u16::from(px[2]) * 29) / 256) as u8
        })
        .collect();
    let sun_mask_image = native_world::lightmap_texture(
        u32::from(primary.width),
        u32::from(primary.height),
        TextureFormat::R8Unorm,
        luma,
    );
    let sun_mask_source_name = primary
        .name
        .and_then(|name| s.cstr(name).ok())
        .unwrap_or("<unnamed lightmap primary>")
        .to_owned();

    let secondary_b = page
        .secondary_b
        .ok_or(WorldLightmapGap::MissingSecondaryB)?;

    if secondary_b.format != 34 {
        return Err(WorldLightmapGap::UnsupportedSecondaryBFormat(
            secondary_b.format,
        ));
    }
    if secondary_b.width == 0 || secondary_b.height == 0 || secondary_b.depth != 1 {
        return Err(WorldLightmapGap::InvalidDimensions {
            width: secondary_b.width,
            height: secondary_b.height,
            depth: secondary_b.depth,
        });
    }
    let needed = usize::from(secondary_b.width) * usize::from(secondary_b.height) * 4;
    if secondary_b.source_len < needed {
        return Err(WorldLightmapGap::Truncated {
            needed,
            have: secondary_b.source_len,
        });
    }
    let bytes = s
        .source_slice(secondary_b.source_offset, needed)
        .map_err(|_| WorldLightmapGap::Truncated {
            needed,
            have: secondary_b.source_len,
        })?;
    let secondary_b_image = native_world::lightmap_texture(
        secondary_b.width.into(),
        secondary_b.height.into(),
        TextureFormat::Rg16Unorm,
        bytes.to_vec(),
    );

    Ok(WorldLightmap {
        primary_image: Some(primary_image),
        secondary_image: Some(secondary_image),
        secondary_b_image: Some(secondary_b_image),
        ambient_image,
        directional_image,
        sun_mask_image,
        ambient_source_name,
        sun_mask_source_name,
        ambient_size: secondary_size,
        sun_mask_size: primary_size,
    })
}

fn r5g6b5_page_payloads(
    source: &[u8],
    width: usize,
    page_height: usize,
) -> Result<(Vec<u8>, Vec<u8>), WorldLightmapGap> {
    let page_pixels = width * page_height;
    let needed = page_pixels * 2 * 2;
    let source = source.get(..needed).ok_or(WorldLightmapGap::Truncated {
        needed,
        have: source.len(),
    })?;
    let mut ambient = Vec::with_capacity(page_pixels * 4);
    let mut directional = Vec::with_capacity(page_pixels * 4);
    for (page, out) in [(0, &mut ambient), (1, &mut directional)] {
        let base = page * page_pixels * 2;
        for i in 0..page_pixels {
            let o = base + i * 2;
            let packed = u16::from_le_bytes([source[o], source[o + 1]]);
            let r = ((packed >> 11) & 0x1f) as u8;
            let g = ((packed >> 5) & 0x3f) as u8;
            let b = (packed & 0x1f) as u8;
            out.extend_from_slice(&[
                (r << 3) | (r >> 2),
                (g << 2) | (g >> 4),
                (b << 3) | (b >> 2),
                255,
            ]);
        }
    }
    Ok((ambient, directional))
}

fn decode_bc1_level(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let blocks_wide = width.div_ceil(4) as usize;
    let blocks_high = height.div_ceil(4) as usize;
    let needed = blocks_wide * blocks_high * 8;
    if data.len() < needed {
        return Err("truncated BC1 lightmap".into());
    }
    let mut out = vec![0; width as usize * height as usize * 4];
    let mut tile = [0u8; 64];
    for block_y in 0..blocks_high {
        for block_x in 0..blocks_wide {
            let offset = (block_y * blocks_wide + block_x) * 8;
            bcdec_rs::bc1(&data[offset..offset + 8], &mut tile, 16);
            for y in 0..4 {
                for x in 0..4 {
                    let dx = block_x * 4 + x;
                    let dy = block_y * 4 + y;
                    if dx < width as usize && dy < height as usize {
                        let destination = (dy * width as usize + dx) * 4;
                        let source = (y * 4 + x) * 4;
                        out[destination..destination + 4]
                            .copy_from_slice(&tile[source..source + 4]);
                    }
                }
            }
        }
    }
    Ok(out)
}

fn no_geometry<E>(_: E) -> WorldMeshError {
    WorldMeshError::NoGeometry
}
