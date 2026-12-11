use crate::{SurfaceCastsSunShadow, SurfaceDrawFields, WorldMeshError};
use asset_model::{normalize_or_up, unpack_color, unpack_unit_vec};

pub struct NativeVertices {
    packed_vertices: Vec<[u8; 44]>,
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    tangents: Vec<[f32; 4]>,
    colors: Vec<[f32; 4]>,
    texture_uvs: Vec<[f32; 2]>,
    lightmap_uvs: Vec<[f32; 2]>,
    min: [f32; 3],
    max: [f32; 3],
}

pub fn capture_vertices(
    vertex_count: usize,
    read_u8: impl Fn(usize, usize) -> Result<u8, WorldMeshError>,
    read_u32: impl Fn(usize, usize) -> Result<u32, WorldMeshError>,
    read_f32: impl Fn(usize, usize) -> Result<f32, WorldMeshError>,
) -> Result<NativeVertices, WorldMeshError> {
    let mut out = NativeVertices {
        packed_vertices: Vec::with_capacity(vertex_count),
        positions: Vec::with_capacity(vertex_count),
        normals: Vec::with_capacity(vertex_count),
        tangents: Vec::with_capacity(vertex_count),
        colors: Vec::with_capacity(vertex_count),
        texture_uvs: Vec::with_capacity(vertex_count),
        lightmap_uvs: Vec::with_capacity(vertex_count),
        min: [f32::INFINITY; 3],
        max: [f32::NEG_INFINITY; 3],
    };

    for i in 0..vertex_count {
        let v = i * asset_iw4::size::GFX_WORLD_VERTEX;
        let mut packed = [0u8; 44];
        for (offset, byte) in packed.iter_mut().enumerate() {
            *byte = read_u8(v, offset)?;
        }
        out.packed_vertices.push(packed);
        let xyz = [read_f32(v, 0)?, read_f32(v, 4)?, read_f32(v, 8)?];
        for axis in 0..3 {
            out.min[axis] = out.min[axis].min(xyz[axis]);
            out.max[axis] = out.max[axis].max(xyz[axis]);
        }
        out.positions.push(xyz);
        out.normals
            .push(normalize_or_up(unpack_unit_vec(read_u32(v, 36)?)));
        let tangent = normalize_or_up(unpack_unit_vec(read_u32(v, 40)?));
        out.tangents
            .push([tangent[0], tangent[1], tangent[2], read_f32(v, 12)?]);
        out.colors.push(unpack_color(read_u32(v, 16)?));
        out.texture_uvs.push([read_f32(v, 20)?, read_f32(v, 24)?]);
        out.lightmap_uvs.push([read_f32(v, 28)?, read_f32(v, 32)?]);
    }

    Ok(out)
}

fn append_surface_indices(
    packed_indices: &mut Vec<u32>,
    first_vertex: usize,
    vertex_count: usize,
    base_index: usize,
    tri_count: usize,
    world_vertex_count: usize,
    world_index_count: usize,
    read_index: impl Fn(usize) -> Result<u16, WorldMeshError>,
) -> Result<Option<u32>, WorldMeshError> {
    if first_vertex + vertex_count > world_vertex_count
        || base_index + tri_count * 3 > world_index_count
    {
        return Ok(None);
    }
    let start = packed_indices.len() as u32 as usize;
    for t in 0..tri_count * 3 {
        let absolute = first_vertex + read_index((base_index + t) * 2)? as usize;
        if absolute >= world_vertex_count {
            packed_indices.truncate(start);
            return Ok(None);
        }
        packed_indices.push(absolute as u32);
    }
    Ok(Some((tri_count * 3) as u32))
}

/// Common camera ranges and fixed cell-row allocation for native world walks.
pub fn begin_dpvs(
    lit: [u32; 2],
    emissive: [u32; 2],
    additional: Vec<crate::CameraSurfRange>,
    cell_count: usize,
    static_counts: [usize; 2],
) -> crate::DpvsWorldData {
    let mut out = crate::DpvsWorldData::new(crate::CameraSurfRanges::new(
        crate::CameraSurfRange {
            kind: crate::CameraRangeKind::LitOpaque,
            begin: lit[0],
            end: lit[1],
        },
        additional,
    ));
    out.cell_count = cell_count;
    [out.lit_opaque_begin, out.lit_opaque_end] = lit;
    [out.emissive_surfs_begin, out.emissive_surfs_end] = emissive;
    [out.static_surface_count, out.static_surface_count_no_decal] = static_counts;
    out
}

pub fn initialize_dpvs_cells(out: &mut crate::DpvsWorldData) {
    out.cell_roots = vec![dpvs_iw4::SurfRange::default(); out.cell_count].into();
    out.aabb_trees = vec![Vec::new(); out.cell_count];
    out.aabb_smodel_indices = vec![Vec::new(); out.cell_count];
}

pub fn capture_bsp<P: Copy>(
    out: &mut crate::DpvsWorldData,
    planes: Option<P>,
    nodes: Option<P>,
    plane_count: usize,
    node_count: usize,
    read_f32: impl Fn(P, usize, usize) -> Result<f32, WorldMeshError>,
    read_u8: impl Fn(P, usize, usize) -> Result<u8, WorldMeshError>,
    read_u16: impl Fn(P, usize) -> Result<u16, WorldMeshError>,
) -> Result<(), WorldMeshError> {
    if let (Some(planes), Some(nodes)) = (planes, nodes) {
        out.planes.reserve(plane_count);
        for i in 0..plane_count {
            let row = i * 20;
            out.planes.push(dpvs_iw4::CPlane {
                normal: [
                    read_f32(planes, row, 0)?,
                    read_f32(planes, row, 4)?,
                    read_f32(planes, row, 8)?,
                ],
                dist: read_f32(planes, row, 12)?,
                r#type: read_u8(planes, row, 16)?,
            });
        }
        out.nodes.reserve(node_count);
        for i in 0..node_count {
            out.nodes.push(read_u16(nodes, i * 2)?);
        }
    }
    Ok(())
}

pub fn capture_sorted_surfaces(
    out: &mut crate::DpvsWorldData,
    count: usize,
    read: impl Fn(usize) -> Result<u16, WorldMeshError>,
) -> Result<(), WorldMeshError> {
    out.sorted_surf_index.reserve(count);
    for i in 0..count {
        out.sorted_surf_index.push(read(i * 2)?);
    }
    Ok(())
}

pub struct NativeSurfaceLayout {
    pub stride: usize,
    pub vertex_layer: usize,
    pub first_vertex: usize,
    pub vertex_count: usize,
    pub tri_count: usize,
    pub base_index: usize,
    pub material: usize,
    pub lightmap: usize,
    pub reflection_probe: usize,
    pub primary_light: usize,
    pub flags: usize,
}

#[derive(Clone, Copy)]
pub enum NativeSurfacePolicy {
    Iw5,
    T5 { skip_sky: bool },
}

pub struct NativeSurfaces {
    policy: NativeSurfacePolicy,
    packed_indices: Vec<u32>,
    surface_index_ranges: Vec<(u32, u32)>,
    authored_lightmapped: Vec<bool>,
    surface_lightmap_indices: Vec<u8>,
    pub surface_materials: Vec<Option<usize>>,
    surface_primary_lights: Vec<u8>,
    surface_reflection_probes: Vec<u8>,
    surface_casts_sun_shadow: crate::SurfaceCastsSunShadow,
    pub surface_vertex_layer: Vec<i32>,
    pub surface_first_vertex: Vec<u32>,
    pub surface_vertex_count: Vec<u32>,
    surface_draw_fields: Vec<crate::SurfaceDrawFields>,
    skipped_surfaces: usize,
    skipped_sky_surfaces: usize,
    skipped_shadowcaster_surfaces: usize,
    unrouted_surfaces: usize,
    undecided_state_bits_surfaces: usize,
    sky_material: Option<usize>,
}

pub fn capture_surfaces(
    surface_count: usize,
    world_vertex_count: usize,
    world_index_count: usize,
    lightmap_count: usize,
    layout: NativeSurfaceLayout,
    policy: NativeSurfacePolicy,
    materials: &asset_material::MaterialCatalog,
    material_slot: impl Fn(usize, usize) -> fastfile_iw4::Ptr,
    read_i32: impl Fn(usize, usize) -> Result<i32, WorldMeshError>,
    read_u8: impl Fn(usize, usize) -> Result<u8, WorldMeshError>,
    read_u16: impl Fn(usize, usize) -> Result<u16, WorldMeshError>,
    read_u32: impl Fn(usize, usize) -> Result<u32, WorldMeshError>,
    read_index: impl Fn(usize) -> Result<u16, WorldMeshError>,
) -> Result<NativeSurfaces, WorldMeshError> {
    let t5 = matches!(policy, NativeSurfacePolicy::T5 { .. });
    let skip_sky = matches!(policy, NativeSurfacePolicy::T5 { skip_sky: true });
    let mut out = NativeSurfaces {
        policy,
        packed_indices: Vec::new(),
        surface_index_ranges: Vec::with_capacity(surface_count),
        authored_lightmapped: Vec::with_capacity(surface_count),
        surface_lightmap_indices: Vec::with_capacity(surface_count),
        surface_materials: Vec::with_capacity(surface_count),
        surface_primary_lights: Vec::with_capacity(surface_count),
        surface_reflection_probes: Vec::with_capacity(surface_count),
        surface_casts_sun_shadow: SurfaceCastsSunShadow::with_len(surface_count),
        surface_vertex_layer: Vec::with_capacity(surface_count),
        surface_first_vertex: Vec::with_capacity(surface_count),
        surface_vertex_count: Vec::with_capacity(surface_count),
        surface_draw_fields: Vec::with_capacity(surface_count),
        sky_material: None,
        skipped_surfaces: 0usize,
        skipped_sky_surfaces: 0usize,
        skipped_shadowcaster_surfaces: 0usize,
        unrouted_surfaces: 0usize,
        undecided_state_bits_surfaces: 0usize,
    };

    for i in 0..surface_count {
        let row = i * layout.stride;
        let vertex_layer_data = read_i32(row, layout.vertex_layer)?;
        let first_vertex = read_u32(row, layout.first_vertex)? as usize;
        let vertex_count = read_u16(row, layout.vertex_count)? as usize;
        let tri_count = read_u16(row, layout.tri_count)? as usize;
        let base_index = read_u32(row, layout.base_index)? as usize;
        let lightmap_index = read_u8(row, layout.lightmap)? as usize;
        let material = materials.material_index(material_slot(row, layout.material));
        let authored = material.and_then(|index| materials.materials.get(index.get()));
        let pass = crate::surface_pass(authored);
        const T5_MATERIAL_GAME_FLAG_SKY: u8 = 8;
        const DRAW_SURF_CASTS_SUN_SHADOW: u64 = 1 << 20;
        let is_sky = pass.sky
            || (t5 && authored.is_some_and(|m| m.info_game_flags & T5_MATERIAL_GAME_FLAG_SKY != 0));
        if t5 && is_sky && out.sky_material.is_none() {
            out.sky_material = material.map(|index| index.get());
        }
        let is_shadowcaster = pass.shadow_only;
        if is_sky {
            out.skipped_sky_surfaces += 1;
        }
        out.unrouted_surfaces += usize::from(pass.unrouted);
        out.undecided_state_bits_surfaces += usize::from(pass.state_bits_undecided);
        out.authored_lightmapped
            .push(lightmap_index < lightmap_count && (t5 || pass.takes_lightmap()));
        out.surface_lightmap_indices
            .push(lightmap_index.min(255) as u8);
        out.surface_materials.push(material.map(|i| i.get()));
        out.surface_primary_lights
            .push(read_u8(row, layout.primary_light)?);
        out.surface_reflection_probes
            .push(read_u8(row, layout.reflection_probe)?);

        let flags = read_u8(row, layout.flags)?;
        if if t5 {
            flags & 1 != 0
                && authored.is_some_and(|m| m.draw_surf & DRAW_SURF_CASTS_SUN_SHADOW != 0)
        } else {
            flags != 0
        } {
            out.surface_casts_sun_shadow.set(i);
        }
        out.surface_vertex_layer.push(vertex_layer_data);
        out.surface_first_vertex.push(first_vertex as u32);
        out.surface_vertex_count.push(vertex_count as u32);
        out.surface_draw_fields.push(SurfaceDrawFields {
            first_vertex: first_vertex as u32,
            tri_count: tri_count as u16,
            base_index: base_index as u32,
            lightmap_index: lightmap_index.min(255) as u8,
            reflection_probe_index: read_u8(row, layout.reflection_probe)?,
            primary_light_index: read_u8(row, layout.primary_light)?,
        });
        let range_start = out.packed_indices.len() as u32;

        if is_sky && skip_sky {
            out.surface_index_ranges.push((range_start, 0));
            continue;
        }
        if is_shadowcaster {
            out.skipped_shadowcaster_surfaces += 1;
            out.surface_index_ranges.push((range_start, 0));
            continue;
        }

        let count = append_surface_indices(
            &mut out.packed_indices,
            first_vertex,
            vertex_count,
            base_index,
            tri_count,
            world_vertex_count,
            world_index_count,
            &read_index,
        )?;
        out.skipped_surfaces += usize::from(count.is_none());
        out.surface_index_ranges.push((
            range_start,
            match count {
                Some(n) if t5 => n,
                Some(_) => out.packed_indices.len() as u32 - range_start,
                None => 0,
            },
        ));
    }

    Ok(out)
}

impl NativeSurfaces {
    pub fn stats(
        &self,
        vertices: &NativeVertices,
        bounds: Option<[u32; 6]>,
    ) -> crate::WorldMeshStats {
        crate::WorldMeshStats {
            vertices: vertices.positions.len(),
            triangles: self.packed_indices.len() / 3,
            surfaces: self.surface_materials.len(),
            skipped_surfaces: self.skipped_surfaces
                + self.skipped_shadowcaster_surfaces
                + if matches!(self.policy, NativeSurfacePolicy::T5 { skip_sky: true }) {
                    self.skipped_sky_surfaces
                } else {
                    0
                },
            sky_surfaces: self.skipped_sky_surfaces,
            sky_material: self.sky_material,
            unrouted_surfaces: self.unrouted_surfaces,
            undecided_state_bits_surfaces: self.undecided_state_bits_surfaces,
            min: vertices.min,
            max: vertices.max,
            bounds: bounds.map(|bits| bits.map(f32::from_bits)),
        }
    }

    pub fn lightmapped(
        &mut self,
        lightmap: &Result<Vec<Option<crate::WorldLightmap>>, crate::WorldLightmapGap>,
    ) -> Vec<bool> {
        let authored = std::mem::take(&mut self.authored_lightmapped);
        match lightmap {
            Ok(pages) if matches!(self.policy, NativeSurfacePolicy::Iw5) => authored
                .into_iter()
                .zip(self.surface_lightmap_indices.iter().copied())
                .map(|(authored, index)| {
                    authored && pages.get(index as usize).and_then(|p| p.as_ref()).is_some()
                })
                .collect(),
            Ok(_) => authored,
            Err(_) => vec![false; self.surface_materials.len()],
        }
    }

    pub fn batches(
        &self,
        vertices: &NativeVertices,
        lightmapped: &[bool],
    ) -> (Vec<crate::WorldBatch>, Vec<(usize, u32, u32)>) {
        let vertex_count = vertices.positions.len();
        let surface_streams = crate::WorldSurfaceStreams {
            index_ranges: &self.surface_index_ranges,
            materials: &self.surface_materials,
            lightmapped,
            lightmap_indices: &self.surface_lightmap_indices,
            primary_lights: &self.surface_primary_lights,
            reflection_probes: &self.surface_reflection_probes,
        };
        if matches!(self.policy, NativeSurfacePolicy::T5 { .. }) {
            crate::make_nonempty_material_batches(
                vertex_count,
                &self.packed_indices,
                surface_streams,
            )
        } else {
            crate::make_material_batches(vertex_count, &self.packed_indices, surface_streams)
        }
    }
}

#[derive(Default)]
pub struct NativeWorldLighting {
    pub primary_lights: Vec<crate::WorldPrimaryLight>,
    pub light_defs: Vec<crate::CapturedLightDef>,
    pub sun_primary_light_count: u32,
    pub sun_stages: Vec<crate::MapSunStage>,
    pub light_region_hulls: Option<Vec<Vec<crate::WorldLightRegionHull>>>,
    pub reflection_probes: Vec<crate::WorldReflectionProbe>,
    pub outdoor_image_name: Option<String>,
    pub outdoor_lookup: [u32; 16],
    pub sky_dynamic_intensity: Option<[f32; 4]>,
    pub t5_sun_parse_exposure: Option<f32>,
    pub t5_sun_light: Option<crate::WorldSunLight>,
    pub t5_tree_scatter_intensity: Option<f32>,
    pub t5_tree_scatter_amount: Option<f32>,
    pub t5_exposure_volume_count: u32,
}

pub fn assemble_draw(
    family: asset_core::FamilyId,
    vertices: NativeVertices,
    surfaces: NativeSurfaces,
    stats: crate::WorldMeshStats,
    vertex_layer: Vec<u8>,
    lightmap: Result<Vec<Option<crate::WorldLightmap>>, crate::WorldLightmapGap>,
    surface_lightmapped: Vec<bool>,
    (batches, surface_batch_ranges): (Vec<crate::WorldBatch>, Vec<(usize, u32, u32)>),
    dpvs: crate::DpvsWorldData,
    lighting: NativeWorldLighting,
) -> crate::WorldDraw {
    crate::WorldDraw {
        space: Default::default(),
        sky_model: None,
        batches,
        lightmap,
        stats,
        packed_vertices: crate::WorldVertexPayload::Captured {
            family,
            rows: vertices.packed_vertices.into(),
        },
        vertex_layer,
        surface_first_vertex: surfaces.surface_first_vertex,
        surface_draw_fields: surfaces.surface_draw_fields,
        positions: vertices.positions.into(),
        normals: vertices.normals.into(),
        tangents: vertices.tangents.into(),
        colors: vertices.colors.into(),
        texture_uvs: vertices.texture_uvs.into(),
        lightmap_uvs: vertices.lightmap_uvs.into(),
        packed_indices: surfaces.packed_indices.into(),
        surface_index_ranges: surfaces.surface_index_ranges,
        surface_batch_ranges,
        surface_lightmapped,
        surface_lightmap_indices: surfaces.surface_lightmap_indices,
        surface_reflection_probes: surfaces.surface_reflection_probes,
        surface_primary_lights: surfaces.surface_primary_lights,
        sort_key_distortion: None,
        capture: crate::world_capture_from_casters(surfaces.surface_casts_sun_shadow),
        brush_models: Vec::new(),
        brush_model_bounds: Vec::new(),
        surface_materials: surfaces.surface_materials,
        primary_lights: lighting.primary_lights,
        light_defs: lighting.light_defs,
        sun_primary_light_count: lighting.sun_primary_light_count,
        sun_stages: lighting.sun_stages,
        light_region_hulls: lighting.light_region_hulls,
        shadow_geometry: Vec::new(),
        reflection_probes: lighting.reflection_probes,
        dpvs,
        atlas_layers: Vec::new(),
        atlas_doors: Vec::new(),
        outdoor_image_name: lighting.outdoor_image_name,
        outdoor_image: None,
        outdoor_lookup: lighting.outdoor_lookup,
        sun_effects: None,
        t6_exposure: None,
        t5_sun_parse_exposure: lighting.t5_sun_parse_exposure,
        sky_dynamic_intensity: lighting.sky_dynamic_intensity,
        t5_sun_light: lighting.t5_sun_light,
        t5_tree_scatter_intensity: lighting.t5_tree_scatter_intensity,
        t5_tree_scatter_amount: lighting.t5_tree_scatter_amount,
        t5_exposure_volume_count: lighting.t5_exposure_volume_count,
    }
}

pub fn read_vec3(
    read: impl Fn(usize) -> Result<f32, WorldMeshError>,
) -> Result<[f32; 3], WorldMeshError> {
    Ok([read(0)?, read(4)?, read(8)?])
}

pub fn read_vec4(
    read: impl Fn(usize) -> Result<f32, WorldMeshError>,
) -> Result<[f32; 4], WorldMeshError> {
    Ok([read(0)?, read(4)?, read(8)?, read(12)?])
}

pub fn read_hull_axis(
    read: impl Fn(usize) -> Result<f32, WorldMeshError>,
) -> Result<[[f32; 3]; 2], WorldMeshError> {
    Ok([read_vec3(&read)?, read_vec3(|off| read(12 + off))?])
}

pub fn append_portal_vertices(
    out: &mut asset_transport::cooked_bundle::CookedRows<[f32; 3]>,
    count: usize,
    read: impl Fn(usize, usize) -> Result<f32, WorldMeshError>,
) -> Result<(), WorldMeshError> {
    for i in 0..count {
        out.push(read_vec3(|off| read(i * 12, off))?);
    }
    Ok(())
}

fn append_smodel_indices(
    indices: &mut Vec<u16>,
    count: usize,
    read: impl Fn(usize) -> Result<u16, WorldMeshError>,
) -> Result<u16, WorldMeshError> {
    let mut written = 0u16;
    for i in 0..count {
        indices.push(read(i * 2)?);
        written += 1;
    }
    Ok(written)
}

pub fn capture_reflection_probes(
    count: usize,
    image: impl Fn(usize) -> Option<usize>,
    read: impl Fn(usize, usize) -> Result<f32, WorldMeshError>,
) -> Result<Vec<crate::WorldReflectionProbe>, WorldMeshError> {
    let mut probes = Vec::with_capacity(count);
    for i in 0..count {
        probes.push(crate::WorldReflectionProbe {
            image: image(i),
            lighting_sh: None,
            origin: read_vec3(|off| read(i, off))?,
        });
    }
    Ok(probes)
}

/// A native cell layout supplies offsets; readers normalize pointers and
/// retain their family's error handling. Adapters may resolve neighbors by
/// stored index or by a cell address without duplicating portal decoding.
#[derive(Clone, Copy)]
pub struct NativePortalLayout {
    pub portal_count: usize,
    pub portals: usize,
    pub portal_stride: usize,
    pub plane: usize,
    pub vertex_count: usize,
    pub vertices: usize,
    pub hull_axis: usize,
    pub probe_count: usize,
    pub probes: usize,
    pub read_empty_portals: bool,
    pub read_empty_probes: bool,
}

pub struct NativePortalReader<'a, P> {
    pub offset: &'a dyn Fn(P, usize) -> P,
    pub i32: &'a dyn Fn(P, usize) -> Result<i32, WorldMeshError>,
    pub u8: &'a dyn Fn(P, usize) -> Result<u8, WorldMeshError>,
    pub f32: &'a dyn Fn(P, usize) -> Result<f32, WorldMeshError>,
    pub pointer: &'a dyn Fn(P, usize) -> Result<Option<P>, WorldMeshError>,
}

pub fn capture_cell_portals<P: Copy>(
    out: &mut crate::DpvsWorldData,
    cell: P,
    layout: NativePortalLayout,
    reader: &NativePortalReader<'_, P>,
    neighbor: impl Fn(P) -> Result<u16, WorldMeshError>,
) -> Result<(), WorldMeshError> {
    let count = (reader.i32)(cell, layout.portal_count)?.max(0) as usize;
    let mut portals = Vec::with_capacity(count);
    if (count > 0 || layout.read_empty_portals)
        && let Some(base) = (reader.pointer)(cell, layout.portals)?
    {
        for i in 0..count {
            let portal = (reader.offset)(base, i * layout.portal_stride);
            let plane = read_vec4(|off| (reader.f32)(portal, layout.plane + off))?;
            let neighbor = neighbor(portal)?;
            let vertex_count = (reader.u8)(portal, layout.vertex_count)? as usize;
            let vert_start = out.portal_verts.len();
            if let Some(vertices) = (reader.pointer)(portal, layout.vertices)? {
                append_portal_vertices(&mut out.portal_verts, vertex_count, |row, off| {
                    (reader.f32)((reader.offset)(vertices, row), off)
                })?;
            }
            let hull_axis = read_hull_axis(|off| (reader.f32)(portal, layout.hull_axis + off))?;
            portals.push(crate::OwnedPortal {
                plane,
                neighbor,
                vert_start,
                vert_count: out.portal_verts.len() - vert_start,
                hull_axis: Some(hull_axis),
            });
        }
    }
    out.portals_per_cell.push(portals);
    let count = (reader.u8)(cell, layout.probe_count)? as usize;
    let mut probes = Vec::with_capacity(count);
    if (count > 0 || layout.read_empty_probes)
        && let Some(base) = (reader.pointer)(cell, layout.probes)?
    {
        for i in 0..count {
            probes.push((reader.u8)(base, i)?);
        }
    }
    out.cell_reflection_probes.push(probes);
    Ok(())
}

pub fn capture_aabb_tree<P: Copy>(
    out: &mut crate::DpvsWorldData,
    cell: usize,
    count: usize,
    stride: usize,
    smodel_count_offset: usize,
    children_first: bool,
    no_decal_ranges: bool,
    read_u16: impl Fn(usize, usize) -> Result<u16, WorldMeshError>,
    read_indices_ptr: impl Fn(usize) -> Result<Option<P>, WorldMeshError>,
    read_index: impl Fn(P, usize) -> Result<u16, WorldMeshError>,
    read_bounds: impl Fn(usize) -> Result<dpvs_iw4::Bounds, WorldMeshError>,
    read_children: impl Fn(usize) -> Result<i32, WorldMeshError>,
) -> Result<(), WorldMeshError> {
    out.cell_roots[cell] = dpvs_iw4::SurfRange {
        start: read_u16(0, 28)?,
        count: read_u16(0, 26)?,
    };
    let mut nodes = Vec::with_capacity(count);
    let mut smodel_indices = Vec::with_capacity(count);
    for j in 0..count {
        let row = j * stride;
        let children = if children_first {
            Some(read_children(row)?)
        } else {
            None
        };
        let smodel_count = read_u16(row, smodel_count_offset)? as usize;
        let smodel_index_start = smodel_indices.len() as u32;
        let smodel_index_count = match read_indices_ptr(row)? {
            Some(indices) => append_smodel_indices(&mut smodel_indices, smodel_count, |off| {
                read_index(indices, off)
            })?,
            None => 0,
        };
        nodes.push(dpvs_iw4::AabbNodeView {
            bounds: read_bounds(row)?,
            child_count: read_u16(row, 24)?,
            children_offset: match children {
                Some(offset) => offset,
                None => read_children(row)?,
            },
            start_surf: read_u16(row, 28)?,
            surface_count: read_u16(row, 26)?,
            start_surf_no_decal: if no_decal_ranges {
                read_u16(row, 32)?
            } else {
                0
            },
            surface_count_no_decal: if no_decal_ranges {
                read_u16(row, 30)?
            } else {
                0
            },
            smodel_index_start,
            smodel_index_count,
        });
    }
    out.aabb_trees[cell] = nodes;
    out.aabb_smodel_indices[cell] = smodel_indices;
    Ok(())
}

pub fn lightmap_texture(
    width: u32,
    height: u32,
    format: wgpu_types::TextureFormat,
    pixels: Vec<u8>,
) -> asset_material::TextureData {
    let mut image = asset_material::TextureData::new(
        wgpu_types::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        wgpu_types::TextureDimension::D2,
        pixels,
        format,
        true,
    );
    image.sampler = Some(asset_material::linear_sampler());
    image
}

pub fn lightmap_sizes(
    primary_width: u16,
    primary_height: u16,
    primary_depth: u16,
    secondary_width: u16,
    page_height: usize,
) -> Result<(glam::UVec2, glam::UVec2), crate::WorldLightmapGap> {
    if primary_width == 0 || primary_height == 0 || primary_depth != 1 {
        return Err(crate::WorldLightmapGap::InvalidDimensions {
            width: primary_width,
            height: primary_height,
            depth: primary_depth,
        });
    }
    let primary = glam::UVec2::new(u32::from(primary_width), u32::from(primary_height));
    let secondary = glam::UVec2::new(u32::from(secondary_width), page_height as u32);
    if primary.x * secondary.y != primary.y * secondary.x {
        return Err(crate::WorldLightmapGap::MismatchedAspectRatio { primary, secondary });
    }
    Ok((primary, secondary))
}

pub fn capture_primary_light(
    is_sun: bool,
    [color, direction, origin, radius, cos_outer, cos_inner]: [usize; 6],
    read_u8: impl Fn(usize) -> Result<u8, WorldMeshError>,
    read_f32: impl Fn(usize) -> Result<f32, WorldMeshError>,
    def_name: impl FnOnce() -> Option<String>,
) -> Result<crate::WorldPrimaryLight, WorldMeshError> {
    Ok(crate::WorldPrimaryLight {
        is_sun,
        light_type: read_u8(0)?,
        can_cast_shadow: read_u8(1)? != 0,
        exponent: read_u8(2)?,
        color: read_vec3(|off| read_f32(color + off))?,
        direction: read_vec3(|off| read_f32(direction + off))?,
        origin: read_vec3(|off| read_f32(origin + off))?,
        radius: read_f32(radius)?,
        cos_outer: read_f32(cos_outer)?,
        cos_inner: read_f32(cos_inner)?,
        cos_half_fov_expanded: 0.0,
        def_name: def_name(),
        falloff_image_width: None,
        lmap_lookup_start: 0,
        attenuation_image: None,
        attenuation_sampler: 0,
        t5_attenuation: None,
        t5_falloff: None,
        t5_a_ab_b: None,
        t5_angle: None,
        t5_cookie0: None,
        t5_cookie1: None,
        t5_cookie2: None,
        t5_diffuse_color: None,
        t5_specular_color: None,
    })
}

pub fn capture_light_grid<'a>(
    grid: fastfile_iw4::zone::BasicGfxLightGridGeometry,
    codec: &'static asset_model::model_lighting::LightGridCodec,
    slice: impl Fn(fastfile_iw4::Ptr, usize, usize) -> Option<&'a [u8]>,
) -> Option<asset_model::model_lighting::OwnedLightGrid> {
    if grid.row_axis > 2 || grid.col_axis > 2 {
        return None;
    }
    let (Some(row_data_start), Some(raw_row_data), Some(entries), Some(colors)) = (
        grid.row_data_start,
        grid.raw_row_data,
        grid.entries,
        grid.colors,
    ) else {
        return None;
    };
    let row_data_start = slice(row_data_start, 0, grid.row_count * 2)?.to_vec();
    let raw_row_data = slice(raw_row_data, 0, grid.raw_row_data_size)?.to_vec();
    let entries = slice(entries, 0, grid.entry_count * 4)?.to_vec();
    let colors = slice(
        colors,
        0,
        grid.color_count * lighting_iw4::LIGHT_GRID_COLORS_BYTE_COUNT,
    )?
    .to_vec();
    Some(asset_model::model_lighting::OwnedLightGrid {
        hero_lights: Vec::new(),
        mins: grid.mins,
        maxs: grid.maxs,
        row_axis: grid.row_axis as usize,
        col_axis: grid.col_axis as usize,
        color_count: grid.color_count as u32,
        has_light_regions: grid.has_light_regions,
        sun_primary_light_index: grid.sun_primary_light_index,
        row_data_start: row_data_start.into(),
        raw_row_data: raw_row_data.into(),
        entries: entries.into(),
        colors: colors.into(),
        codec,
    })
}
pub fn collect_smodel_lighting_origins<'a>(
    smodel_insts: Option<fastfile_iw4::Ptr>,
    count: usize,
    stride: usize,
    slice: impl Fn(fastfile_iw4::Ptr, usize, usize) -> Option<&'a [u8]>,
) -> Vec<(usize, [f32; 3])> {
    let Some(smodel_insts) = smodel_insts else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let inst = smodel_insts.at(i * stride);
        let Some(bytes) = slice(inst, 0, stride) else {
            continue;
        };
        let Some(origin) = lighting_iw4::lighting_origin_from_inst_bytes(bytes) else {
            continue;
        };
        out.push((i, origin));
    }
    out
}

/// Common placement rows; model identity and trailing fields are family-specific.
pub fn capture_static_models(
    count: usize,
    origin_offset: usize,
    read: impl Fn(usize, usize) -> Result<f32, crate::ModelMeshError>,
    finish: impl Fn(
        usize,
    ) -> Result<
        Option<(asset_material::AssetPointerIdentity, u16, u8, u8, u8)>,
        crate::ModelMeshError,
    >,
) -> Result<Vec<crate::StaticModelInstance>, crate::ModelMeshError> {
    let mut out = Vec::with_capacity(count);
    for index in 0..count {
        let mut axis = [[0.0; 3]; 3];
        for (row, values) in axis.iter_mut().enumerate() {
            for (column, value) in values.iter_mut().enumerate() {
                *value = read(index, origin_offset + 12 + (row * 3 + column) * 4)?;
            }
        }
        let Some((model_slot, cull_dist, reflection_probe_index, primary_light_index, flags)) =
            finish(index)?
        else {
            continue;
        };
        out.push(crate::StaticModelInstance {
            model_slot,
            origin: [
                read(index, origin_offset)?,
                read(index, origin_offset + 4)?,
                read(index, origin_offset + 8)?,
            ],
            axis,
            scale: read(index, origin_offset + 0x30)?,
            cull_dist,
            reflection_probe_index,
            primary_light_index,
            flags,
        });
    }
    Ok(out)
}

/// Decode the common packed XSurface vertex and triangle layout.
pub fn capture_packed_surface(
    surface_index: usize,
    vertex_count: usize,
    tri_count: usize,
    read_byte: impl Fn(usize, usize) -> Result<u8, crate::ModelMeshError>,
    read_index: impl Fn(usize) -> Result<u16, crate::ModelMeshError>,
) -> Result<(asset_core::TriangleMesh, Vec<[u8; 32]>), crate::ModelMeshError> {
    let mut positions = Vec::with_capacity(vertex_count);
    let mut normals = Vec::with_capacity(vertex_count);
    let mut colors = Vec::with_capacity(vertex_count);
    let mut uvs = Vec::with_capacity(vertex_count);
    let mut packed_vertices = Vec::with_capacity(vertex_count);
    let mut indices = Vec::with_capacity(tri_count * 3);
    for vertex in 0..vertex_count {
        let mut packed = [0u8; 32];
        for (offset, byte) in packed.iter_mut().enumerate() {
            *byte = read_byte(vertex, offset)?;
        }
        let word = |offset| u32::from_le_bytes(packed[offset..offset + 4].try_into().unwrap());
        positions.push([
            f32::from_bits(word(0)),
            f32::from_bits(word(4)),
            f32::from_bits(word(8)),
        ]);
        colors.push(unpack_color(word(16)));
        uvs.push(asset_model::unpack_packed_tex_coords(word(20)));
        normals.push(normalize_or_up(unpack_unit_vec(word(24))));
        packed_vertices.push(packed);
    }
    for i in 0..tri_count * 3 {
        let index = read_index(i)?;
        if usize::from(index) >= vertex_count {
            return Err(crate::ModelMeshError::InvalidIndex {
                surface: surface_index,
                index,
                vertices: vertex_count,
            });
        }
        indices.push(u32::from(index));
    }
    Ok((
        asset_core::TriangleMesh {
            positions,
            normals: Some(normals),
            uv0: Some(uvs),
            colors: Some(colors),
            indices,
            ..asset_core::TriangleMesh::default()
        },
        packed_vertices,
    ))
}
