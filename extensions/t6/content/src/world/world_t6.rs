use crate::model::packed_vertex::T6VertexPacker;
use asset_core::TriangleMesh;
use asset_material::WORLD_LAYER_HOST_STRIDE;
use asset_world::native_world;
use asset_world::world_draw::*;
use asset_world::{
    ClipCollisionError, NativeCollisionFamily, NativeCollisionReader, SurfaceCastsSunShadow,
    WorldMeshError, WorldMeshStats, native_extract_bsp_tables, native_extract_cmodels,
    native_extract_mesh_tables, world_capture_from_casters,
};
use ext_t6_fastfile::{LoadedAsset, Ptr, ZoneLoad};
use std::collections::HashMap;

type StaticModelVertexLightingOutput = Result<Vec<Option<[Vec<[u8; 4]>; 4]>>, String>;

fn iw4_ptr(p: Ptr) -> fastfile_iw4::Ptr {
    fastfile_iw4::Ptr {
        block: p.block,
        offset: p.offset,
    }
}

fn t6_ptr(p: fastfile_iw4::Ptr) -> Ptr {
    Ptr {
        block: p.block,
        offset: p.offset,
    }
}

fn mesh_err(_: String) -> WorldMeshError {
    WorldMeshError::NoGeometry
}

pub struct Reader<'a>(pub &'a ZoneLoad);
impl<'a> Reader<'a> {
    pub fn bytes(&self, p: Ptr, len: usize) -> Result<&'a [u8], String> {
        self.0
            .blocks
            .bytes(p, len)
            .map_err(|e| format!("T6 data: {e:?}"))
    }
    pub fn word(b: &[u8], at: usize) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            b.get(at..at + 4)
                .ok_or("short T6 record")?
                .try_into()
                .unwrap(),
        ))
    }
    pub fn ptr(b: &[u8], at: usize) -> Result<Ptr, String> {
        let raw = Self::word(b, at)?;
        if raw == 0 || raw >= 0xffff_fffe {
            return Err("missing T6 pointer".into());
        }
        let encoded = raw - 1;
        Ok(Ptr {
            block: (encoded >> 29) as u8,
            offset: encoded & 0x1fff_ffff,
        })
    }
    pub fn u32(&self, p: Ptr) -> Result<u32, String> {
        Self::word(self.bytes(p, 4)?, 0)
    }
    pub fn f32(&self, p: Ptr) -> Result<f32, String> {
        Ok(f32::from_bits(self.u32(p)?))
    }
    pub fn u16(&self, p: Ptr) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.bytes(p, 2)?.try_into().unwrap()))
    }
    pub fn xyz(&self, p: Ptr) -> Result<[f32; 3], String> {
        Ok([self.f32(p)?, self.f32(p.at(4))?, self.f32(p.at(8))?])
    }
    pub fn xyzw(&self, p: Ptr) -> Result<[f32; 4], String> {
        let [x, y, z] = self.xyz(p)?;
        Ok([x, y, z, self.f32(p.at(12))?])
    }
    pub fn text(&self, p: Ptr) -> Result<&'a str, String> {
        core::str::from_utf8(
            self.0
                .blocks
                .cstr(p)
                .map_err(|e| format!("T6 string: {e:?}"))?,
        )
        .map_err(|e| e.to_string())
    }
}

pub fn build_world_draw(
    load: &ZoneLoad,
    asset: &LoadedAsset,
    materials: &asset_material::MaterialCatalog,
    surface_materials: Vec<Option<usize>>,
    surface_layer_formats: &[u8],
    vertex_packer: &mut T6VertexPacker,
) -> Result<WorldDraw, String> {
    use asset_model::{
        half_to_f32, normalize_or_up, unpack_color, unpack_packed_tex_coords, unpack_unit_vec,
    };
    let view = ext_t6_fastfile::world::WorldView::new(load, asset)
        .map_err(|e| format!("T6 world: {e:?}"))?;
    let mut physical = HashMap::new();
    let (mut packed_vertices, mut positions, mut normals, mut tangents) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut colors, mut texture_uvs, mut lightmap_uvs, mut vertex_layer) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut packed_indices, mut surface_index_ranges, mut surface_first_vertex) =
        (Vec::new(), Vec::new(), Vec::new());
    let (mut surface_draw_fields, mut surface_lightmap_indices) = (Vec::new(), Vec::new());
    let (mut surface_reflection_probes, mut surface_primary_lights) = (Vec::new(), Vec::new());
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    let mut caster = SurfaceCastsSunShadow::with_len(view.surfaces().len());

    for (ordinal, surface) in view.surfaces().enumerate() {
        let start = packed_indices.len() as u32;
        let (layer_uvs, layer_normals) =
            layer_extras(surface_layer_formats.get(ordinal).copied().unwrap_or(0))?;
        let layer_stride = 4 * (layer_uvs + layer_normals);
        let layer_base = surface.stream_offset(1).filter(|_| layer_stride != 0);
        for bytes in surface
            .local_indices()
            .map_err(|e| format!("T6 indices: {e:?}"))?
            .as_chunks::<2>()
            .0
        {
            let local = u16::from_le_bytes(*bytes);
            let vertex = surface
                .vertex(local)
                .map_err(|e| format!("T6 vertex: {e:?}"))?;
            let layer_at = layer_base.map(|base| base + usize::from(local) * layer_stride);
            let key = (vertex.stream_offset, layer_at, layer_uvs, layer_normals);
            let index = if let Some(&index) = physical.get(&key) {
                index
            } else {
                let index = positions.len() as u32;
                let pos = vertex.position();
                if pos.iter().any(|x| !x.is_finite()) {
                    return Err("non-finite T6 position".into());
                }
                for axis in 0..3 {
                    min[axis] = min[axis].min(pos[axis]);
                    max[axis] = max[axis].max(pos[axis]);
                }
                let model = vertex_packer.repack(vertex.bytes[..32].try_into().unwrap());
                let word = |at| Reader::word(&model, at).unwrap();
                let uv = unpack_packed_tex_coords(word(20));
                let lmap = Reader::word(vertex.bytes, 32)?;
                let luv = [
                    (lmap & 0xffff) as f32 / 65535.0,
                    (lmap >> 16) as f32 / 65535.0,
                ];
                let normal = normalize_or_up(unpack_unit_vec(word(24)));
                let tangent = normalize_or_up(unpack_unit_vec(word(28)));
                let mut host = [0u8; asset_iw4::size::GFX_WORLD_VERTEX];
                host[..20].copy_from_slice(&model[..20]);
                for (at, value) in [(20, uv[0]), (24, uv[1]), (28, luv[0]), (32, luv[1])] {
                    host[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
                host[36..40].copy_from_slice(&model[24..28]);
                host[40..44].copy_from_slice(&model[28..32]);
                packed_vertices.push(host);
                positions.push(pos);
                normals.push(normal);
                tangents.push([tangent[0], tangent[1], tangent[2], f32::from_bits(word(12))]);
                colors.push(unpack_color(word(16)));
                texture_uvs.push(uv);
                lightmap_uvs.push(luv);
                let mut layer = [0u8; WORLD_LAYER_HOST_STRIDE];
                if let Some(at) = layer_at {
                    let raw = view
                        .stream1
                        .get(at..at + layer_stride)
                        .ok_or("T6 layer vertex out of range")?;
                    for (i, word) in raw.as_chunks::<4>().0.iter().enumerate() {
                        if i < layer_uvs {
                            for (half, bits) in word.as_chunks::<2>().0.iter().enumerate() {
                                let at = 8 * i + 4 * half;
                                let value = half_to_f32(u16::from_le_bytes(*bits));
                                layer[at..at + 4].copy_from_slice(&value.to_le_bytes());
                            }
                        } else {
                            let at = 24 + 4 * (i - layer_uvs);
                            layer[at..at + 4].copy_from_slice(word);
                        }
                    }
                }
                vertex_layer.extend_from_slice(&layer);
                physical.insert(key, index);
                index
            };
            packed_indices.push(index);
        }
        surface_index_ranges.push((start, packed_indices.len() as u32 - start));
        surface_first_vertex.push(0);
        surface_draw_fields.push(SurfaceDrawFields {
            first_vertex: 0,
            tri_count: surface.triangle_count() as u16,
            base_index: start,
            lightmap_index: surface.lightmap_index(),
            reflection_probe_index: surface.reflection_probe_index(),
            primary_light_index: surface.primary_light_index(),
        });
        surface_lightmap_indices.push(surface.lightmap_index());
        surface_reflection_probes.push(surface.reflection_probe_index());
        surface_primary_lights.push(surface.primary_light_index());
        if surface.flags() & 1 != 0 {
            caster.set(surface.ordinal());
        }
    }

    let n = surface_index_ranges.len();
    if surface_materials.len() != n {
        return Err("T6 surface material count mismatch".into());
    }
    let lightmap_count = Reader::word(&asset.header, 408)?;
    let surface_lightmapped = surface_lightmap_indices
        .iter()
        .map(|&index| u32::from(index) < lightmap_count)
        .collect::<Vec<_>>();
    let (batches, surface_batch_ranges) = make_nonempty_material_batches(
        positions.len(),
        &packed_indices,
        WorldSurfaceStreams {
            index_ranges: &surface_index_ranges,
            materials: &surface_materials,
            lightmapped: &surface_lightmapped,
            lightmap_indices: &surface_lightmap_indices,
            primary_lights: &surface_primary_lights,
            reflection_probes: &surface_reflection_probes,
        },
    );
    let dpvs = read_dpvs(load, asset)?;
    let sun_primary_light_count = Reader::word(&asset.header, 260)?;
    let stats = WorldMeshStats {
        vertices: positions.len(),
        triangles: packed_indices.len() / 3,
        surfaces: n,
        min,
        max,
        bounds: Some([min[0], min[1], min[2], max[0], max[1], max[2]]),
        unrouted_surfaces: surface_materials
            .iter()
            .filter(|index| index.and_then(|i| materials.materials.get(i)).is_none())
            .count(),
        ..Default::default()
    };
    Ok(WorldDraw {
        space: Default::default(),
        batches,
        sky_model: None,
        lightmap: Err(WorldLightmapGap::Missing),
        stats,
        packed_vertices: WorldVertexPayload::Captured {
            family: crate::ID,
            rows: packed_vertices.into(),
        },
        vertex_layer,
        surface_first_vertex,
        surface_draw_fields,
        positions: positions.into(),
        normals: normals.into(),
        tangents: tangents.into(),
        colors: colors.into(),
        texture_uvs: texture_uvs.into(),
        lightmap_uvs: lightmap_uvs.into(),
        packed_indices: packed_indices.into(),
        surface_index_ranges,
        surface_batch_ranges,
        surface_lightmapped,
        surface_lightmap_indices,
        surface_reflection_probes,
        surface_primary_lights,
        sort_key_distortion: None,
        capture: world_capture_from_casters(caster),
        brush_models: Vec::new(),
        brush_model_bounds: Vec::new(),
        surface_materials,
        primary_lights: primary_lights(load, &asset.header, sun_primary_light_count)?,
        light_defs: Vec::new(),
        sun_primary_light_count,
        sun_stages: Vec::new(),
        light_region_hulls: None,
        shadow_geometry: Vec::new(),
        reflection_probes: Vec::new(),
        dpvs,
        atlas_layers: Vec::new(),
        atlas_doors: Vec::new(),
        outdoor_image_name: None,
        outdoor_image: None,
        outdoor_lookup: [0; 16],
        sun_effects: None,
        t5_sun_parse_exposure: None,
        t6_exposure: Some(f32::from_bits(Reader::word(&asset.header, 184)?)),
        sky_dynamic_intensity: Some(core::array::from_fn(|i| {
            f32::from_bits(Reader::word(&asset.header, 356 + 4 * i).unwrap())
        })),
        t5_sun_light: None,
        t5_tree_scatter_intensity: None,
        t5_tree_scatter_amount: None,
        t5_exposure_volume_count: 0,
    })
}

fn layer_extras(world_vert_format: u8) -> Result<(usize, usize), String> {
    const TABLE: [(usize, usize); 9] = [
        (0, 0),
        (1, 0),
        (1, 1),
        (2, 0),
        (2, 1),
        (2, 2),
        (3, 0),
        (3, 1),
        (3, 2),
    ];
    TABLE
        .get(usize::from(world_vert_format))
        .copied()
        .ok_or_else(|| format!("T6 world vertex format {world_vert_format}"))
}

fn read_dpvs(load: &ZoneLoad, asset: &LoadedAsset) -> Result<DpvsWorldData, String> {
    use dpvs_iw4::Bounds;
    let r = Reader(load);
    let h = &asset.header;
    let count = |at| Reader::word(h, at).map(|n| n as usize);
    let ptr = |at| Reader::ptr(h, at);
    let mut out = DpvsWorldData::new(CameraSurfRanges::new(
        CameraSurfRange {
            kind: CameraRangeKind::LitOpaque,
            begin: Reader::word(h, 792)?,
            end: Reader::word(h, 796)?,
        },
        vec![
            CameraSurfRange {
                kind: CameraRangeKind::LitTrans,
                begin: Reader::word(h, 800)?,
                end: Reader::word(h, 804)?,
            },
            CameraSurfRange {
                kind: CameraRangeKind::Emissive,
                begin: Reader::word(h, 808)?,
                end: Reader::word(h, 812)?,
            },
            CameraSurfRange {
                kind: CameraRangeKind::Emissive,
                begin: Reader::word(h, 816)?,
                end: Reader::word(h, 820)?,
            },
        ],
    ));
    out.lit_opaque_begin = Reader::word(h, 792)?;
    out.lit_opaque_end = Reader::word(h, 796)?;
    out.emissive_surfs_begin = Reader::word(h, 808)?;
    out.emissive_surfs_end = Reader::word(h, 820)?;
    out.static_surface_count = count(788)?;
    out.static_surface_count_no_decal = out.static_surface_count;
    out.cell_count = count(372)?;
    native_world::capture_bsp(
        &mut out,
        Some(ptr(376)?),
        Some(ptr(380)?),
        count(8)?,
        count(12)?,
        |p, row, off| r.f32(p.at((row + off) as u32)).map_err(mesh_err),
        |p, row, off| {
            r.bytes(p.at((row + off) as u32), 1)
                .map(|b| b[0])
                .map_err(mesh_err)
        },
        |p, off| r.u16(p.at(off as u32)).map_err(mesh_err),
    )
    .map_err(|e| format!("T6 BSP: {e:?}"))?;
    let static_count = out.static_surface_count;
    if static_count > 0 {
        let sorted = ptr(864)?;
        native_world::capture_sorted_surfaces(&mut out, static_count, |off| {
            r.u16(sorted.at(off as u32)).map_err(mesh_err)
        })
        .map_err(|e| format!("T6 sorted surfaces: {e:?}"))?;
    }
    let surfaces = ptr(872)?;
    for i in 0..count(16)? {
        let p = surfaces.at(i as u32 * 80 + 56);
        out.surface_bounds
            .push(Bounds::from_mins_maxs(r.xyz(p)?, r.xyz(p.at(12))?));
    }
    native_world::initialize_dpvs_cells(&mut out);
    let cells = ptr(392)?;
    for i in 0..out.cell_count {
        let p = cells.at(i as u32 * 48);
        let cell = r.bytes(p, 48)?;
        let nc = r.u32(p.at(24))? as usize;
        if nc > 0 {
            let trees = Reader::ptr(cell, 28).map_err(|_| "missing T6 cell trees")?;
            native_world::capture_aabb_tree(
                &mut out,
                i,
                nc,
                40,
                30,
                true,
                false,
                |row, off| r.u16(trees.at((row + off) as u32)).map_err(mesh_err),
                |row| {
                    Ok(Reader::ptr(r.bytes(trees.at(row as u32), 40).map_err(mesh_err)?, 32).ok())
                },
                |ids, off| r.u16(ids.at(off as u32)).map_err(mesh_err),
                |row| {
                    let t = trees.at(row as u32);
                    let (mins, maxs) = (
                        r.xyz(t).map_err(mesh_err)?,
                        r.xyz(t.at(12)).map_err(mesh_err)?,
                    );
                    Ok(if (0..3).all(|k| mins[k] <= maxs[k]) {
                        Bounds::from_mins_maxs(mins, maxs)
                    } else {
                        Bounds::default()
                    })
                },
                |row| {
                    let native_offset =
                        r.u32(trees.at((row + 36) as u32)).map_err(mesh_err)? as i32;
                    if native_offset > 0 && native_offset % 40 != 0 {
                        return Err(WorldMeshError::InvalidAabbChildrenOffset {
                            offset: native_offset,
                            stride: 40,
                        });
                    }
                    Ok(if native_offset > 0 {
                        native_offset / 40 * dpvs_iw4::AABB_NODE_STRIDE as i32
                    } else {
                        native_offset
                    })
                },
            )
            .map_err(|_| "T6 visibility tree invalid")?;
            for node in &mut out.aabb_trees[i] {
                node.start_surf_no_decal = node.start_surf;
                node.surface_count_no_decal = node.surface_count;
            }
        }
        let pc = r.u32(p.at(32))? as usize;
        let portals = Reader::ptr(cell, 36).ok();
        let mut owned = Vec::with_capacity(pc);
        for j in 0..pc {
            let q = portals.ok_or("missing T6 portals")?.at(j as u32 * 92);
            let bytes = r.bytes(q, 92)?;
            let vertices = Reader::ptr(bytes, 36)?;
            let vc = usize::from(bytes[40]);
            let start = out.portal_verts.len();
            native_world::append_portal_vertices(&mut out.portal_verts, vc, |row, off| {
                r.f32(vertices.at((row + off) as u32)).map_err(mesh_err)
            })
            .map_err(|e| format!("T6 portal verts: {e:?}"))?;
            let neighbor = ((r.u32(q.at(32))?.wrapping_sub(1) & 0x1fff_ffff)
                .checked_sub(cells.offset)
                .ok_or("T6 portal cell pointer")?)
                / 48;
            let hull_axis = native_world::read_hull_axis(|off| {
                r.f32(q.at((44 + off) as u32)).map_err(mesh_err)
            })
            .map_err(|e| format!("T6 portal hull: {e:?}"))?;
            owned.push(OwnedPortal {
                plane: r.xyzw(q.at(12))?,
                neighbor: neighbor as u16,
                vert_start: start,
                vert_count: vc,
                hull_axis: Some(hull_axis),
            });
        }
        out.portals_per_cell.push(owned);
        let mut probes = Vec::new();
        if let Ok(list) = Reader::ptr(cell, 44) {
            probes.extend_from_slice(r.bytes(list, usize::from(cell[40]))?);
        }
        out.cell_reflection_probes.push(probes);
    }
    if count(784)? > 0 {
        let instances = ptr(868)?;
        for i in 0..count(784)? {
            let p = instances.at(i as u32 * 36);
            out.smodel_bounds
                .push(Bounds::from_mins_maxs(r.xyz(p)?, r.xyz(p.at(12))?));
        }
    }
    out.checked().map_err(|e| e.to_string())
}

pub fn entity_string(load: &ZoneLoad) -> Result<&str, String> {
    let asset = load
        .assets
        .iter()
        .find(|a| a.ty == ext_t6_fastfile::AssetType::MapEnts)
        .ok_or("T6 map entities missing")?;
    Reader(load).text(Reader::ptr(&asset.header, 4)?)
}

pub fn build_clip_collision(load: &ZoneLoad) -> Result<asset_world::ClipCollision, String> {
    use asset_world::ClipBrush;
    let asset = load
        .assets
        .iter()
        .find(|a| {
            matches!(
                a.ty,
                ext_t6_fastfile::AssetType::ClipMap | ext_t6_fastfile::AssetType::ClipMapPvs
            )
        })
        .ok_or("T6 clipmap missing")?;
    let r = Reader(load);
    let h = &asset.header;
    let word = |at| Reader::word(h, at);
    let ptr = |at| Reader::ptr(h, at);
    let mut out = asset_world::ClipCollision::default();

    let brush_count = u16::from_le_bytes(h[64..66].try_into().unwrap()) as usize;
    if brush_count > 0 {
        let table = ptr(68)?;
        out.brushes.reserve(brush_count);
        for i in 0..brush_count {
            let p = table.at(i as u32 * 96);
            let b = r.bytes(p, 96)?;
            let (mins, maxs) = (r.xyz(p)?, r.xyz(p.at(16))?);
            let mut planes = Vec::with_capacity(6);
            let mut flags = Vec::with_capacity(6);
            for side in 0..2 {
                for axis in 0..3 {
                    let mut plane = [0.0; 4];
                    plane[axis] = if side == 0 { -1.0 } else { 1.0 };
                    plane[3] = if side == 0 { -mins[axis] } else { maxs[axis] };
                    planes.push(plane);
                    flags.push(treyarch_surface_flags(Reader::word(
                        b,
                        60 + side * 12 + axis * 4,
                    )?));
                }
            }
            let count = Reader::word(b, 28)? as usize;
            if count > 0 {
                let sides = Reader::ptr(b, 32)?;
                for j in 0..count {
                    let sb = r.bytes(sides.at(j as u32 * 12), 12)?;
                    planes.push(r.xyzw(Reader::ptr(sb, 0)?)?);
                    flags.push(treyarch_surface_flags(Reader::word(sb, 8)?));
                }
            }
            out.brushes.push(ClipBrush {
                planes,
                contents: Reader::word(b, 12)?,
                plane_surface_flags: flags,
                glass_encoded: 0,
            });
        }
    }

    let static_count = word(84)?;
    if static_count != 0 {
        let table = ptr(88)?;
        let mut models = HashMap::new();
        out.static_models.reserve(static_count as usize);
        for index in 0..static_count {
            let row = table.at(index * 84);
            let Some(model_asset) = load.asset_in(asset, row.at(4)) else {
                return Err(format!("T6 collision static model {index} is unresolved"));
            };
            let key = std::ptr::from_ref(model_asset);
            if let std::collections::hash_map::Entry::Vacant(e) = models.entry(key) {
                let model = crate::model::model_skel_t6::T6Model::new(load, model_asset)
                    .ok_or("T6 collision model missing")?;
                let (coll_lod, contents, surfaces) =
                    model.collision().ok_or("T6 model collision invalid")?;
                let coll = clipmap_iw4::XModelColl {
                    coll_lod,
                    contents,
                    surfs: surfaces
                        .into_iter()
                        .map(|surface| clipmap_iw4::XModelCollSurf {
                            tris: surface
                                .tris
                                .into_iter()
                                .map(|tri| clipmap_iw4::XModelCollTri {
                                    plane: tri.plane,
                                    svec: tri.svec,
                                    tvec: tri.tvec,
                                })
                                .collect(),
                            midpoint: surface.midpoint,
                            half_size: surface.half_size,
                            bone_idx: i32::from(surface.bone),
                            contents: surface.contents,
                            surf_flags: treyarch_surface_flags(surface.surf_flags),
                        })
                        .collect(),
                };
                e.insert((model.name().unwrap_or("").to_owned(), coll));
            }
            let (name, coll) = &models[&key];
            let (mins, maxs) = (r.xyz(row.at(60))?, r.xyz(row.at(72))?);
            out.static_models.push(asset_world::ClipPlacedStaticModel {
                index,
                name: name.clone(),
                model: clipmap_iw4::ClipStaticModel {
                    origin: r.xyz(row.at(12))?,
                    inv_scaled_axis: [r.xyz(row.at(24))?, r.xyz(row.at(36))?, r.xyz(row.at(48))?],
                    bounds_mid: core::array::from_fn(|axis| (mins[axis] + maxs[axis]) * 0.5),
                    bounds_half: core::array::from_fn(|axis| (maxs[axis] - mins[axis]) * 0.5),
                    coll: clipmap_iw4::XModelColl {
                        contents: r.u32(row.at(8))?,
                        ..coll.clone()
                    },
                },
            });
        }
    }

    let opt_ptr = |at| ptr(at).ok().map(iw4_ptr);
    let geom = fastfile_iw4::ClipMapGeometry {
        material_count: word(16)? as usize,
        materials: opt_ptr(20),
        leafbrush_node_count: word(32)? as usize,
        leafbrush_nodes: opt_ptr(36),
        node_count: word(92)? as usize,
        nodes: opt_ptr(96),
        leaf_count: word(100)? as usize,
        leaves: opt_ptr(104),
        vert_count: word(108)? as usize,
        verts: opt_ptr(112),
        tri_count: word(116)? as usize,
        tri_indices: opt_ptr(120),
        tri_edge_is_walkable: opt_ptr(124),
        partition_count: word(128)? as usize,
        collision_partitions: opt_ptr(132),
        aabb_tree_count: word(136)? as usize,
        collision_aabb_trees: opt_ptr(140),
        cmodel_count: word(144)? as usize,
        cmodels: opt_ptr(148),
        ..Default::default()
    };
    let reader = NativeCollisionReader {
        slice: &|p, off, len| load.blocks.bytes(t6_ptr(p).at(off as u32), len).ok(),
        pointer: &|p, off| {
            load.blocks
                .ptr_at(t6_ptr(p).at(off as u32))
                .map(|opt| match opt {
                    Some(ptr) => fastfile_iw4::ZonePtr::Offset(iw4_ptr(ptr)),
                    None => fastfile_iw4::ZonePtr::Null,
                })
                .map_err(|_| ClipCollisionError::Truncated)
        },
        alias: &|p| p,
        string: &|p| r.text(t6_ptr(p)).ok(),
        wide: false,
        family: NativeCollisionFamily::T6,
        remap_flags: treyarch_surface_flags,
    };
    native_extract_mesh_tables(&reader, geom, &mut out).map_err(|e| e.to_string())?;
    native_extract_bsp_tables(&reader, geom, &mut out).map_err(|e| e.to_string())?;
    native_extract_cmodels(&reader, geom, &mut out).map_err(|e| e.to_string())?;
    out.validate(crate::ID).map_err(|error| error.to_string())?;
    Ok(out)
}

fn sun_diffuse(world: &[u8]) -> Result<[f32; 4], String> {
    let f = |at| Reader::word(world, at).map(f32::from_bits);
    let light = f(148)?;
    Ok([f(136)? * light, f(140)? * light, f(144)? * light, 0.0])
}

fn primary_lights(
    load: &ZoneLoad,
    world_header: &[u8],
    sun_count: u32,
) -> Result<Vec<asset_world::WorldPrimaryLight>, String> {
    let Some(world) = load
        .assets
        .iter()
        .find(|asset| asset.ty == ext_t6_fastfile::AssetType::ComWorld)
    else {
        return Ok(Vec::new());
    };
    let r = Reader(load);
    let count = Reader::word(&world.header, 8)?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let table = Reader::ptr(&world.header, 12)?;
    let mut lights = Vec::with_capacity(count as usize);
    for i in 0..count {
        let p = table.at(i * 196);
        let h = r.bytes(p, 196)?;
        let is_sun = i != 0 && i <= sun_count;
        let mut light = native_world::capture_primary_light(
            is_sun,
            [8, 20, 32, 44, 48, 52],
            |off| Ok(h[off]),
            |off| r.f32(p.at(off as u32)).map_err(mesh_err),
            || {
                Reader::ptr(h, 192)
                    .ok()
                    .and_then(|p| r.text(p).ok())
                    .map(str::to_owned)
            },
        )
        .map_err(|e| format!("T6 primary light: {e:?}"))?;
        light.light_type = match light.light_type {
            3 | 4 => lighting_iw4::GFX_LIGHT_TYPE_SPOT,
            5 => lighting_iw4::GFX_LIGHT_TYPE_OMNI,
            t => t,
        };
        light.cos_half_fov_expanded = r.f32(p.at(56))?;
        light.t5_falloff = Some(r.xyzw(p.at(96))?);
        light.t5_angle = Some(r.xyzw(p.at(112))?);
        light.t5_a_ab_b = Some(r.xyzw(p.at(128))?);
        light.t5_cookie0 = Some(r.xyzw(p.at(144))?);
        light.t5_cookie1 = Some(r.xyzw(p.at(160))?);
        light.t5_cookie2 = Some(r.xyzw(p.at(176))?);
        light.t5_diffuse_color = Some(if is_sun {
            sun_diffuse(world_header)?
        } else {
            r.xyzw(p.at(80))?
        });
        lights.push(light);
    }
    Ok(lights)
}

pub fn light_grid(
    load: &ZoneLoad,
    world: &LoadedAsset,
) -> Result<asset_model::OwnedLightGrid, String> {
    let r = Reader(load);
    let grid = world
        .header
        .get(464..536)
        .ok_or("T6 light grid header missing")?;
    let half = |at| u16::from_le_bytes(grid[at..at + 2].try_into().unwrap());
    let (mins, maxs) = ([half(4), half(6), half(8)], [half(10), half(12), half(14)]);
    let (row_axis, col_axis) = (
        Reader::word(grid, 20)? as usize,
        Reader::word(grid, 24)? as usize,
    );
    if row_axis > 2 || col_axis > 2 || row_axis == col_axis {
        return Err("T6 light grid axes invalid".into());
    }
    let rows = usize::from(
        maxs[row_axis]
            .checked_sub(mins[row_axis])
            .ok_or("T6 light grid bounds inverted")?,
    ) + 1;
    let coefficient_count = Reader::word(grid, 56)?;
    let (color_count, color_ptr, color_stride, codec) = if coefficient_count != 0 {
        (
            coefficient_count,
            60,
            ext_t6_fastfile::light_grid::COEFFICIENT_ROW_BYTES,
            &crate::model::lighting::CODEC,
        )
    } else {
        (
            Reader::word(grid, 48)?,
            52,
            lighting_iw4::LIGHT_GRID_COLORS_BYTE_COUNT,
            &asset_model::RGB8_LIGHT_GRID_CODEC,
        )
    };
    if color_count == 0 {
        return Err("T6 light grid palette empty".into());
    }
    let data = |at, len| r.bytes(Reader::ptr(grid, at)?, len).map(<[u8]>::to_vec);
    let entries = data(44, Reader::word(grid, 40)? as usize * 4)?;
    if entries.as_chunks::<4>().0.iter().any(|entry| {
        let index = u16::from_le_bytes([entry[0], entry[1]]);
        index != u16::MAX && u32::from(index) >= color_count
    }) {
        return Err("T6 light grid color index invalid".into());
    }
    Ok(asset_model::OwnedLightGrid {
        hero_lights: Vec::new(),
        mins,
        maxs,
        row_axis,
        col_axis,
        color_count,
        has_light_regions: false,
        sun_primary_light_index: Reader::word(grid, 0)?,
        row_data_start: data(28, rows * 2)?.into(),
        raw_row_data: data(36, Reader::word(grid, 32)? as usize)?.into(),
        entries: entries.into(),
        colors: data(color_ptr, color_count as usize * color_stride)?.into(),
        codec,
    })
}

fn smodel_table(world: &LoadedAsset, ptr_off: usize) -> Result<(u32, Option<Ptr>), String> {
    let count = Reader::word(&world.header, 784)?;
    Ok((
        count,
        (count > 0)
            .then(|| Reader::ptr(&world.header, ptr_off))
            .transpose()?,
    ))
}

pub fn static_model_placements(
    load: &ZoneLoad,
    world: &LoadedAsset,
    mut mesh_of: impl FnMut(Ptr) -> Option<usize>,
) -> Result<Vec<Option<asset_world::StaticModelPlacement>>, String> {
    use glam::{Mat3, Quat, Vec3};
    let (count, Some(rows)) = smodel_table(world, 876)? else {
        return Ok(Vec::new());
    };
    let r = Reader(load);
    (0..count)
        .map(|i| {
            let row = rows.at(i * 152);
            let Some(mesh) = mesh_of(row.at(56)) else {
                return Ok(None);
            };
            let origin = r.xyz(row.at(4))?;
            let axis = [r.xyz(row.at(16))?, r.xyz(row.at(28))?, r.xyz(row.at(40))?];
            let scale = r.f32(row.at(52))?;
            let cull_dist = r.f32(row.at(0))?;
            let tail = r.bytes(row.at(96), 3)?;
            let basis = Mat3::from_cols_array_2d(&axis);
            Ok(Some(asset_world::StaticModelPlacement {
                mesh,
                transform: asset_world::ModelTransform {
                    translation: Vec3::from_array(origin),
                    rotation: Quat::from_mat3(&basis),
                    scale: Vec3::splat(scale),
                },
                origin,
                axis,
                scale,
                cull_dist: if cull_dist.is_finite() {
                    cull_dist.clamp(0.0, f32::from(u16::MAX)) as u16
                } else {
                    0
                },
                reflection_probe_index: tail[2],
                primary_light_index: tail[0],
                flags: 0,
            }))
        })
        .collect()
}

pub fn static_model_vertex_lighting(
    load: &ZoneLoad,
    world: &LoadedAsset,
) -> StaticModelVertexLightingOutput {
    let (count, Some(rows)) = smodel_table(world, 876)? else {
        return Ok(Vec::new());
    };
    let r = Reader(load);
    (0..count)
        .map(|i| {
            let mut lods: [Vec<[u8; 4]>; 4] = Default::default();
            for (lod, colors) in lods.iter_mut().enumerate() {
                let info = r.bytes(rows.at(i * 152 + 104 + lod as u32 * 12), 12)?;
                let n = usize::from(u16::from_le_bytes([info[8], info[9]]));
                if let (Ok(p), true) = (Reader::ptr(info, 0), n > 0) {
                    *colors = r.bytes(p, n * 4)?.as_chunks::<4>().0.to_vec();
                }
            }
            Ok(lods.iter().any(|lod| !lod.is_empty()).then_some(lods))
        })
        .collect()
}

pub fn static_model_lighting_palette(
    load: &ZoneLoad,
    world: &LoadedAsset,
) -> Result<Vec<u16>, String> {
    let (count, Some(rows)) = smodel_table(world, 876)? else {
        return Ok(Vec::new());
    };
    let r = Reader(load);
    (0..count).map(|i| r.u16(rows.at(i * 152 + 70))).collect()
}

pub fn static_model_lighting_origins(
    load: &ZoneLoad,
    world: &LoadedAsset,
) -> Result<Vec<(usize, [f32; 3])>, String> {
    let (count, instances) = smodel_table(world, 868)?;
    Ok(native_world::collect_smodel_lighting_origins(
        instances.map(iw4_ptr),
        count as usize,
        36,
        |p, off, len| load.blocks.bytes(t6_ptr(p).at(off as u32), len).ok(),
    ))
}

fn surface_collision(
    load: &ZoneLoad,
    surface: Ptr,
) -> Result<asset_world::XSurfaceCollisionPayload, String> {
    let r = Reader(load);
    let raw = r.bytes(surface, 80)?;
    let tri_limit = usize::from(r.u16(surface.at(6))?);
    let count = usize::from(raw[1]);
    let mut lists = Vec::with_capacity(count);
    if count != 0 {
        let rows = Reader::ptr(raw, 40)?;
        for index in 0..count {
            let row = rows.at(index as u32 * 12);
            let (tri_offset, tri_count) = (r.u16(row.at(4))?, r.u16(row.at(6))?);
            let end = usize::from(tri_offset) + usize::from(tri_count);
            if end > tri_limit {
                return Err("T6 rigid triangle range invalid".into());
            }
            let tree = load
                .blocks
                .ptr_at(row.at(8))
                .map_err(|e| format!("T6 collision tree: {e:?}"))?
                .map(
                    |tree| -> Result<asset_world::OwnedXSurfaceCollisionTree, String> {
                        let h = r.bytes(tree, 40)?;
                        let (node_count, leaf_count) = (Reader::word(h, 24)?, Reader::word(h, 32)?);
                        let nodes = if node_count != 0 {
                            let rows = Reader::ptr(h, 28)?;
                            (0..node_count)
                                .map(|i| {
                                    let row = rows.at(i * 16);
                                    Ok(asset_iw4::XSurfaceCollisionNode {
                                        mins: [r.u16(row)?, r.u16(row.at(2))?, r.u16(row.at(4))?],
                                        maxs: [
                                            r.u16(row.at(6))?,
                                            r.u16(row.at(8))?,
                                            r.u16(row.at(10))?,
                                        ],
                                        child_begin_index: r.u16(row.at(12))?,
                                        child_count: r.u16(row.at(14))?,
                                    })
                                })
                                .collect::<Result<Vec<_>, String>>()?
                        } else {
                            Vec::new()
                        };
                        let leafs = if leaf_count != 0 {
                            let rows = Reader::ptr(h, 36)?;
                            (0..leaf_count)
                                .map(|i| {
                                    Ok(asset_iw4::XSurfaceCollisionLeaf {
                                        triangle_begin_index: r.u16(rows.at(i * 2))?,
                                    })
                                })
                                .collect::<Result<Vec<_>, String>>()?
                        } else {
                            Vec::new()
                        };
                        asset_iw4::validate_xsurface_collision_ranges(
                            &nodes,
                            &leafs,
                            usize::from(tri_offset),
                            end,
                        )
                        .map_err(|e| format!("T6 collision tree ranges: {e:?}"))?;
                        Ok(asset_world::OwnedXSurfaceCollisionTree {
                            trans: r.xyz(tree)?,
                            scale: r.xyz(tree.at(12))?,
                            nodes,
                            leafs,
                        })
                    },
                )
                .transpose()?;
            lists.push(asset_world::OwnedXRigidVertListCollision {
                tri_offset,
                tri_count,
                tree,
            });
        }
    }
    Ok(asset_world::XSurfaceCollisionPayload::Iw4(lists))
}

pub fn model_mesh(
    load: &ZoneLoad,
    model: crate::model::model_skel_t6::T6Model<'_>,
    skel: asset_model::ModelSkel,
) -> Result<asset_world::ModelMesh, String> {
    let mut surfaces = Vec::with_capacity(skel.surface_vertex_ranges.len());
    for (surface, &(first, count)) in skel.surface_vertex_ranges.iter().enumerate() {
        let end = first
            .checked_add(count)
            .ok_or("T6 model vertex range overflow")?;
        let &(start, length) = skel
            .surface_index_ranges
            .get(surface)
            .ok_or("T6 model index range missing")?;
        let indices = skel
            .indices
            .get(start..start + length)
            .ok_or("T6 model indices missing")?
            .iter()
            .map(|&index| {
                (index as usize)
                    .checked_sub(first)
                    .filter(|&i| i < count)
                    .map(|i| i as u32)
                    .ok_or_else(|| "T6 model index outside surface".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mesh = TriangleMesh {
            positions: skel.positions[first..end].to_vec(),
            normals: Some(skel.normals().skip(first).take(count).collect()),
            colors: Some(skel.colors().skip(first).take(count).collect()),
            uv0: Some(skel.uvs().skip(first).take(count).collect()),
            indices,
            ..TriangleMesh::default()
        };
        surfaces.push(asset_world::model_mesh::ModelSurfaceDraw {
            mesh,
            material: skel
                .surface_materials
                .get(surface)
                .copied()
                .flatten()
                .map(|index| index.get()),
            packed_vertices: skel.packed_vertices[first..end].to_vec(),
            xsurface_plus_1: Some(0),
            xsurface_base_index: 0,
            xsurface_vert_offset: 0,
            collision: surface_collision(
                load,
                model.surface_ptr(surface).ok_or("T6 surface missing")?,
            )?,
        });
    }
    let mut lod_surfaces: [Vec<asset_world::model_mesh::ModelSurfaceDraw>; 4] = Default::default();
    for (lod, &(first, count)) in skel.lod_surf_span.iter().enumerate() {
        let (first, end) = (usize::from(first), usize::from(first) + usize::from(count));
        if end > surfaces.len() {
            return Err("T6 model LOD surface range invalid".into());
        }
        lod_surfaces[lod] = surfaces[first..end].to_vec();
    }
    Ok(asset_world::ModelMesh {
        name: skel.name,
        lod_surfaces,
        vertices: skel.positions.len(),
        triangles: skel.indices.len() / 3,
        lod_smc: skel.lod_smc,
        lod: skel.lod,
    })
}

pub fn treyarch_surface_flags(flags: u32) -> u32 {
    let mantle_on = flags & 0x0400_0000 != 0;
    let mantle_over = flags & 0x0800_0000 != 0;
    (flags & !0x1e00_0000)
        | if mantle_on { 0x0200_0000 } else { 0 }
        | if mantle_over { 0x0400_0000 } else { 0 }
}
