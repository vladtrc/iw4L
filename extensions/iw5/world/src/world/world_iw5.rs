use dpvs_iw4::{Bounds, SurfRange};
use ext_iw5_fastfile::size as sz;
use ext_iw5_fastfile::{
    GfxImageGeometry, GfxWorldGeometry, MAX_LIGHTMAP_PAGES, ZonePtr, ZoneStream,
};
use wgpu_types::TextureFormat;

use asset_material::MaterialCatalog;
use asset_world::native_world;
use asset_world::world_draw::{
    CameraRangeKind, CameraSurfRange, CameraSurfRanges, CapturedLightDef, DpvsWorldData,
    OwnedPortal, WorldDraw, WorldLightRegionHull, WorldLightmap, WorldLightmapGap,
    WorldPrimaryLight, WorldReflectionProbe, primary_mask_payload, scatter_vertex_layer_type3,
    secondary_page_payloads,
};
use asset_world::world_mesh::WorldMeshError;

fn iw4_ptr(p: ext_iw5_fastfile::Ptr) -> fastfile_iw4::Ptr {
    fastfile_iw4::Ptr {
        block: p.block,
        offset: p.offset,
    }
}

pub fn build_iw5_world_draw(
    s: &ZoneStream<'_>,
    geometry: GfxWorldGeometry,
    materials: MaterialCatalog,
) -> Result<(WorldDraw, MaterialCatalog), WorldMeshError> {
    let (Some(vertices), Some(indices)) = (geometry.vertices, geometry.indices) else {
        return Err(WorldMeshError::NoGeometry);
    };
    let Some(surfaces) = geometry.surfaces else {
        return Err(WorldMeshError::NoGeometry);
    };

    let native_vertices = native_world::capture_vertices(
        geometry.vertex_count,
        |row, off| s.u8_at(vertices.at(row), off).map_err(native_error),
        |row, off| s.u32_at(vertices.at(row), off).map_err(native_error),
        |row, off| s.f32_at(vertices.at(row), off).map_err(native_error),
    )?;

    let laf = s.layout(20, 24);
    let mut native_surfaces = native_world::capture_surfaces(
        geometry.surface_count,
        geometry.vertex_count,
        geometry.index_count,
        geometry.lightmap_count,
        native_world::NativeSurfaceLayout {
            stride: s.layout(sz::GFX_SURFACE, 32),
            vertex_layer: 0,
            first_vertex: 4,
            vertex_count: 8,
            tri_count: 10,
            base_index: 12,
            material: 16,
            lightmap: laf,
            reflection_probe: laf + 1,
            primary_light: laf + 2,
            flags: laf + 3,
        },
        native_world::NativeSurfacePolicy::Iw5,
        &materials,
        |row, off| iw4_ptr(surfaces.at(row).at(off)),
        |row, off| s.i32_at(surfaces.at(row), off).map_err(native_error),
        |row, off| s.u8_at(surfaces.at(row), off).map_err(native_error),
        |row, off| s.u16_at(surfaces.at(row), off).map_err(native_error),
        |row, off| s.u32_at(surfaces.at(row), off).map_err(native_error),
        |off| s.u16_at(indices, off).map_err(native_error),
    )?;

    let packed_layer = match (geometry.vertex_layer, geometry.vertex_layer_size) {
        (Some(ptr), n) if n > 0 => s.slice_at(ptr, 0, n).map_err(native_error)?.to_vec(),
        _ => Vec::new(),
    };
    let vertex_layer = scatter_vertex_layer_type3(
        &packed_layer,
        geometry.vertex_count,
        &native_surfaces.surface_first_vertex,
        &native_surfaces.surface_vertex_count,
        &native_surfaces.surface_vertex_layer,
    );

    let stats = native_surfaces.stats(&native_vertices, geometry.bounds);

    let lightmap = decode_lightmaps(s, geometry);
    let surface_lightmapped = native_surfaces.lightmapped(&lightmap);
    let batches = native_surfaces.batches(&native_vertices, &surface_lightmapped);

    let primary_lights = extract_primary_lights(s, geometry.sun_primary_light_count)?;
    let light_defs = capture_iw5_light_defs(s, &materials);
    let light_region_hulls = extract_iw5_light_regions(s, geometry)?;
    let reflection_probes = extract_iw5_reflection_probes(s, geometry, &materials)?;
    let dpvs = extract_iw5_dpvs(s, geometry)?;

    let outdoor_image_name = geometry.outdoor_image.and_then(|slot| {
        materials.image_index(iw4_ptr(slot)).and_then(|index| {
            materials
                .images
                .get(index)
                .map(|image| image.name.to_string())
        })
    });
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
                light_defs,
                sun_primary_light_count: geometry.sun_primary_light_count as u32,
                sun_stages: super::entities::sun_stages_iw5(s),
                light_region_hulls,
                reflection_probes,
                outdoor_image_name,
                outdoor_lookup: geometry.outdoor_lookup,
                ..Default::default()
            },
        ),
        materials,
    ))
}

fn aabb_children_offset(
    s: &ext_iw5_fastfile::ZoneStream<'_>,
    node: ext_iw5_fastfile::Ptr,
) -> Result<i32, WorldMeshError> {
    let offset = s.i32_at(node, s.layout(40, 48)).map_err(native_error)?;
    let stride = s.layout(sz::GFX_AABB_TREE, 56) as i32;
    if offset <= 0 {
        return Ok(offset);
    }
    if offset % stride != 0 {
        return Err(WorldMeshError::InvalidAabbChildrenOffset { offset, stride });
    }
    Ok(offset / stride * dpvs_iw4::AABB_NODE_STRIDE as i32)
}

fn extract_iw5_dpvs(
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
                kind: CameraRangeKind::LitTrans,
                begin: g.lit_trans_surfs_begin,
                end: g.lit_trans_surfs_end,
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
    out.static_surface_count_no_decal = g.static_surface_count_no_decal;

    native_world::capture_bsp(
        &mut out,
        g.planes,
        g.nodes,
        g.plane_count,
        g.node_count,
        |ptr, row, off| s.f32_at(ptr.at(row), off).map_err(native_error),
        |ptr, row, off| s.u8_at(ptr.at(row), off).map_err(native_error),
        |ptr, off| s.u16_at(ptr, off).map_err(native_error),
    )?;
    if let Some(sorted_ptr) = g.sorted_surf_index {
        native_world::capture_sorted_surfaces(
            &mut out,
            g.static_surface_count + g.static_surface_count_no_decal,
            |off| s.u16_at(sorted_ptr, off).map_err(native_error),
        )?;
    }

    if let Some(bounds_ptr) = g.surfaces_bounds {
        out.surface_bounds.reserve(g.surface_count);
        for i in 0..g.surface_count {
            out.surface_bounds
                .push(read_bounds(s, bounds_ptr.at(i * sz::GFX_SURFACE_BOUNDS))?);
        }
    }
    if let Some(skies_ptr) = g.skies {
        for i in 0..g.sky_count {
            let sky = skies_ptr.at(i * s.layout(sz::GFX_SKY, 32));
            let count = s.i32_at(sky, 0).map_err(native_error)?.max(0) as usize;
            let ZonePtr::Offset(arr) = s.ptr_at(sky, s.layout(4, 8)).map_err(native_error)? else {
                continue;
            };
            for j in 0..count {
                out.sky_start_surfs
                    .push(s.u32_at(arr, j * 4).map_err(native_error)?);
            }
        }
    }
    if let Some(insts_ptr) = g.smodel_insts {
        out.smodel_bounds.reserve(g.smodel_count);
        for i in 0..g.smodel_count {
            out.smodel_bounds
                .push(read_bounds(s, insts_ptr.at(i * sz::GFX_STATIC_MODEL_INST))?);
        }
    }

    out.cell_roots = vec![SurfRange::default(); g.cell_count];
    out.aabb_trees = vec![Vec::new(); g.cell_count];
    out.aabb_smodel_indices = vec![Vec::new(); g.cell_count];
    if let (Some(counts_ptr), Some(trees_ptr)) = (g.aabb_tree_counts, g.aabb_trees) {
        for i in 0..g.cell_count {
            let count = s.i32_at(counts_ptr, i * 4).map_err(native_error)?.max(0) as usize;
            if count == 0 {
                continue;
            }
            let tree = match s
                .ptr_at(trees_ptr, i * s.pointer_bytes())
                .map_err(native_error)?
            {
                ZonePtr::Offset(p) => p,
                _ => continue,
            };
            native_world::capture_aabb_tree(
                &mut out,
                i,
                count,
                s.layout(sz::GFX_AABB_TREE, 56),
                34,
                false,
                |row, off| s.u16_at(tree.at(row), off).map_err(native_error),
                |row| {
                    Ok(
                        match s
                            .ptr_at(tree.at(row), s.layout(36, 40))
                            .map_err(native_error)?
                        {
                            ZonePtr::Offset(indices) => Some(indices),
                            _ => None,
                        },
                    )
                },
                |indices, off| s.u16_at(indices, off).map_err(native_error),
                |row| read_bounds(s, tree.at(row)),
                |row| aabb_children_offset(s, tree.at(row)),
            )?;
        }
    }

    if let Some(cells_ptr) = g.cells {
        out.portals_per_cell = Vec::with_capacity(g.cell_count);
        out.cell_reflection_probes = Vec::with_capacity(g.cell_count);
        for i in 0..g.cell_count {
            let cell = cells_ptr.at(i * s.layout(sz::GFX_CELL, 72));
            let portal_count = s.i32_at(cell, 0x18).map_err(native_error)?.max(0) as usize;
            let mut cell_portals = Vec::with_capacity(portal_count);
            let portals_ptr = match s.ptr_at(cell, s.layout(0x1c, 32)).map_err(native_error)? {
                ZonePtr::Offset(p) => Some(p),
                ZonePtr::Null => None,
                _ => None,
            };
            if let Some(arr) = portals_ptr {
                for j in 0..portal_count {
                    let portal = arr.at(j * s.layout(sz::GFX_PORTAL, 80));
                    let plane_off = s.layout(12, 24);
                    let plane = native_world::read_vec4(|off| {
                        s.f32_at(portal, plane_off + off).map_err(native_error)
                    })?;
                    let neighbor = s.u16_at(portal, s.layout(32, 48)).map_err(native_error)?;
                    let vertex_count =
                        s.u8_at(portal, s.layout(0x22, 50)).map_err(native_error)? as usize;
                    let vert_start = out.portal_verts.len();
                    if let ZonePtr::Offset(verts) =
                        s.ptr_at(portal, s.layout(0x1c, 40)).map_err(native_error)?
                    {
                        native_world::append_portal_vertices(
                            &mut out.portal_verts,
                            vertex_count,
                            |row, off| s.f32_at(verts.at(row), off).map_err(native_error),
                        )?;
                    }
                    let axis_off = s.layout(sz::GFX_PORTAL_HULL_AXIS, 52);
                    let hull_axis = native_world::read_hull_axis(|off| {
                        s.f32_at(portal, axis_off + off).map_err(native_error)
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
            let probe_count = s.u8_at(cell, s.layout(0x20, 40)).map_err(native_error)? as usize;
            let mut probes = Vec::with_capacity(probe_count);
            if let ZonePtr::Offset(arr) =
                s.ptr_at(cell, s.layout(0x24, 48)).map_err(native_error)?
            {
                for k in 0..probe_count {
                    probes.push(s.u8_at(arr, k).map_err(native_error)?);
                }
            }
            out.cell_reflection_probes.push(probes);
        }
    }

    out.checked()
}

fn read_bounds(s: &ZoneStream<'_>, p: ext_iw5_fastfile::Ptr) -> Result<Bounds, WorldMeshError> {
    Ok(Bounds::from_mid_half(
        native_world::read_vec3(|off| s.f32_at(p, off).map_err(native_error))?,
        native_world::read_vec3(|off| s.f32_at(p, 12 + off).map_err(native_error))?,
    ))
}

fn extract_iw5_reflection_probes(
    s: &ZoneStream<'_>,
    geometry: GfxWorldGeometry,
    materials: &MaterialCatalog,
) -> Result<Vec<WorldReflectionProbe>, WorldMeshError> {
    let (Some(images), Some(origins)) = (
        geometry.reflection_probes,
        geometry.reflection_probe_origins,
    ) else {
        return Ok(Vec::new());
    };
    native_world::capture_reflection_probes(
        geometry.reflection_probe_count,
        |i| materials.image_index(iw4_ptr(images.at(i * s.pointer_bytes()))),
        |i, off| s.f32_at(origins.at(i * 12), off).map_err(native_error),
    )
}

fn decode_lightmaps(
    s: &ZoneStream<'_>,
    geometry: GfxWorldGeometry,
) -> Result<Vec<Option<WorldLightmap>>, WorldLightmapGap> {
    if geometry.lightmap_count == 0 {
        return Err(WorldLightmapGap::Missing);
    }
    let retain = geometry.lightmap_count.min(MAX_LIGHTMAP_PAGES);
    let mut pages = Vec::with_capacity(retain);
    let mut decoded = 0usize;
    let mut last_err = None;
    for pair in &geometry.lightmaps[..retain] {
        match decode_lightmap_pair(s, pair.primary, pair.secondary) {
            Ok(page) => {
                pages.push(Some(page));
                decoded += 1;
            }
            Err(err) => {
                pages.push(None);
                last_err = Some(err);
            }
        }
    }
    if decoded == 0 {
        return Err(last_err.unwrap_or(WorldLightmapGap::Missing));
    }
    Ok(pages)
}

fn decode_lightmap_pair(
    s: &ZoneStream<'_>,
    primary: Option<GfxImageGeometry>,
    secondary: Option<GfxImageGeometry>,
) -> Result<WorldLightmap, WorldLightmapGap> {
    let image = secondary.ok_or(WorldLightmapGap::MissingSecondary)?;
    let primary = primary.ok_or(WorldLightmapGap::MissingPrimary)?;
    decode_lightmap_images(s, primary, image)
}

fn decode_lightmap_images(
    s: &ZoneStream<'_>,
    primary: GfxImageGeometry,
    image: GfxImageGeometry,
) -> Result<WorldLightmap, WorldLightmapGap> {
    if image.width == 0 || image.height < 2 || !image.height.is_multiple_of(2) || image.depth != 1 {
        return Err(WorldLightmapGap::InvalidDimensions {
            width: image.width,
            height: image.height,
            depth: image.depth,
        });
    }
    if image.format != 21 {
        return Err(WorldLightmapGap::UnsupportedSecondaryFormat(image.format));
    }
    let page_height = usize::from(image.height / 2);
    let row_bytes = usize::from(image.width) * 4;
    let needed = row_bytes * usize::from(image.height);
    if image.source_len < needed {
        return Err(WorldLightmapGap::Truncated {
            needed,
            have: image.source_len,
        });
    }
    let source = s
        .source_slice(image.source_offset, image.source_len)
        .map_err(|_| WorldLightmapGap::Truncated {
            needed,
            have: image.source_len,
        })?;
    let (ambient_rgba, directional_rgba) = secondary_page_payloads(source, row_bytes, page_height)?;
    let (secondary_image, ambient_image, directional_image) =
        native_world::secondary_lightmap_textures(
            image.width,
            image.height,
            ambient_rgba,
            directional_rgba,
        );
    let ambient_source_name = image
        .name
        .and_then(|name| s.cstr(name).ok())
        .unwrap_or("<unnamed lightmap secondary>")
        .to_owned();
    if primary.format != 50 {
        return Err(WorldLightmapGap::UnsupportedPrimaryFormat(primary.format));
    }
    let (primary_size, secondary_size) = native_world::lightmap_sizes(
        primary.width,
        primary.height,
        primary.depth,
        image.width,
        page_height,
    )?;
    let mask_source = s
        .source_slice(primary.source_offset, primary.source_len)
        .map_err(|_| WorldLightmapGap::Truncated {
            needed: usize::from(primary.width) * usize::from(primary.height),
            have: primary.source_len,
        })?;
    let mask_source = primary_mask_payload(mask_source, primary.width, primary.height)?;
    let primary_image = native_world::lightmap_texture(
        u32::from(primary.width),
        u32::from(primary.height),
        TextureFormat::R8Unorm,
        mask_source.to_vec(),
    );
    let sun_mask_image = primary_image.clone();
    let sun_mask_source_name = primary
        .name
        .and_then(|name| s.cstr(name).ok())
        .unwrap_or("<unnamed lightmap primary>")
        .to_owned();
    Ok(WorldLightmap {
        primary_image: Some(primary_image),
        secondary_image: Some(secondary_image),
        secondary_b_image: None,
        ambient_image,
        directional_image,
        sun_mask_image,
        ambient_source_name,
        sun_mask_source_name,
        ambient_size: secondary_size,
        sun_mask_size: primary_size,
    })
}

fn extract_iw5_light_regions(
    s: &ZoneStream<'_>,
    geometry: GfxWorldGeometry,
) -> Result<Option<Vec<Vec<WorldLightRegionHull>>>, WorldMeshError> {
    let Some(regions) = geometry.light_regions else {
        return Ok(None);
    };
    let mut out = Vec::with_capacity(geometry.primary_light_count);
    for i in 0..geometry.primary_light_count {
        let region = regions.at(i * s.layout(sz::GFX_LIGHT_REGION, 16));
        let hull_count = s
            .u32_at(region, 0)
            .map_err(|error| WorldMeshError::Source {
                family: crate::ID,
                detail: error.to_string(),
            })? as usize;
        let mut hulls = Vec::with_capacity(hull_count);
        if hull_count > 0 {
            let ZonePtr::Offset(arr) =
                s.ptr_at(region, s.layout(4, 8))
                    .map_err(|error| WorldMeshError::Source {
                        family: crate::ID,
                        detail: error.to_string(),
                    })?
            else {
                return Err(WorldMeshError::NoGeometry);
            };
            for j in 0..hull_count {
                let hull = arr.at(j * s.layout(sz::GFX_LIGHT_REGION_HULL, 88));
                let mut kdop_mid = [0.0_f32; 9];
                let mut kdop_half = [0.0_f32; 9];
                for k in 0..9 {
                    kdop_mid[k] =
                        s.f32_at(hull, k * 4)
                            .map_err(|error| WorldMeshError::Source {
                                family: crate::ID,
                                detail: error.to_string(),
                            })?;
                    kdop_half[k] =
                        s.f32_at(hull, 36 + k * 4)
                            .map_err(|error| WorldMeshError::Source {
                                family: crate::ID,
                                detail: error.to_string(),
                            })?;
                }
                let axis_count = s.u32_at(hull, 72).map_err(|error| WorldMeshError::Source {
                    family: crate::ID,
                    detail: error.to_string(),
                })? as usize;
                let mut axes = Vec::with_capacity(axis_count);
                if axis_count > 0 {
                    let ZonePtr::Offset(axis_arr) =
                        s.ptr_at(hull, s.layout(76, 80)).map_err(|error| {
                            WorldMeshError::Source {
                                family: crate::ID,
                                detail: error.to_string(),
                            }
                        })?
                    else {
                        return Err(WorldMeshError::NoGeometry);
                    };
                    for k in 0..axis_count {
                        let a = axis_arr.at(k * 20);
                        axes.push(lighting_iw4::LightRegionAxis {
                            dir: [
                                s.f32_at(a, 0).map_err(|error| WorldMeshError::Source {
                                    family: crate::ID,
                                    detail: error.to_string(),
                                })?,
                                s.f32_at(a, 4).map_err(|error| WorldMeshError::Source {
                                    family: crate::ID,
                                    detail: error.to_string(),
                                })?,
                                s.f32_at(a, 8).map_err(|error| WorldMeshError::Source {
                                    family: crate::ID,
                                    detail: error.to_string(),
                                })?,
                            ],
                            mid: s.f32_at(a, 12).map_err(|error| WorldMeshError::Source {
                                family: crate::ID,
                                detail: error.to_string(),
                            })?,
                            half: s.f32_at(a, 16).map_err(|error| WorldMeshError::Source {
                                family: crate::ID,
                                detail: error.to_string(),
                            })?,
                        });
                    }
                }
                hulls.push(WorldLightRegionHull {
                    kdop_mid,
                    kdop_half,
                    axes,
                });
            }
        }
        out.push(hulls);
    }
    Ok(Some(out))
}

fn extract_primary_lights(
    s: &ZoneStream<'_>,
    sun_primary_light_count: usize,
) -> Result<Vec<WorldPrimaryLight>, WorldMeshError> {
    let Some(world) = s.com_world() else {
        return Ok(Vec::new());
    };
    let Some(lights) = world.primary_lights else {
        return Ok(Vec::new());
    };
    let mut output = Vec::with_capacity(world.primary_light_count);
    for index in 0..world.primary_light_count {
        let light = lights.at(index * s.layout(sz::COM_PRIMARY_LIGHT, 88));
        output.push(native_world::capture_primary_light(
            index != 0 && index <= sun_primary_light_count,
            [4, 16, 40, 52, 56, 60],
            |off| s.u8_at(light, off).map_err(native_error),
            |off| s.f32_at(light, off).map_err(native_error),
            || def_name_from_light(s, light),
        )?);
    }
    Ok(output)
}

fn def_name_from_light(s: &ZoneStream<'_>, light: ext_iw5_fastfile::Ptr) -> Option<String> {
    let name_off = s.layout(sz::COM_PRIMARY_LIGHT_DEF_NAME_OFF, 80);
    let ZonePtr::Offset(name_ptr) = s.ptr_at(light, name_off).ok()? else {
        return None;
    };
    s.cstr(name_ptr).ok().map(str::to_owned)
}

pub fn capture_iw5_light_defs(
    s: &ZoneStream<'_>,
    materials: &MaterialCatalog,
) -> Vec<CapturedLightDef> {
    s.light_defs()
        .iter()
        .filter_map(|def| {
            let name = asset_core::AssetRef::decode(def.name.and_then(|p| s.cstr(p).ok())?);
            if name.is_empty() {
                return None;
            }
            let attenuation_image_name = def
                .attenuation_image
                .and_then(|ptr| {
                    materials
                        .image_index(iw4_ptr(ptr))
                        .and_then(|i| materials.images.get(i).map(|image| image.name.to_string()))
                        .or_else(|| image_name_at(s, ptr))
                })
                .or_else(|| {
                    def.attenuation_image_name
                        .and_then(|p| s.cstr(p).ok().map(str::to_owned))
                })
                .filter(|image| !image.is_empty());
            Some(CapturedLightDef {
                namespace: crate::ID,
                name,
                attenuation_image_name,
                attenuation_width: def.attenuation_width,
                attenuation_sampler: def.attenuation_sampler,
                lmap_lookup_start: def.lmap_lookup_start,
            })
        })
        .collect()
}

fn image_name_at(s: &ZoneStream<'_>, img: ext_iw5_fastfile::Ptr) -> Option<String> {
    match s.ptr_at(img, s.layout(sz::GFX_IMAGE_NAME_OFF, 32)) {
        Ok(ZonePtr::Offset(n)) => s.cstr(s.resolve_alias(n)).ok().map(str::to_owned),
        _ => None,
    }
}

fn native_error(error: ext_iw5_fastfile::ZoneError) -> WorldMeshError {
    WorldMeshError::Source {
        family: crate::ID,
        detail: error.to_string(),
    }
}
