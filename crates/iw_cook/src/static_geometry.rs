//! CPU-only preparation of immutable model geometry and draw rows.
use asset_transport::cooked_bundle::{CookedRows, MappedCache};
use std::sync::Arc;

#[derive(Debug)]
pub struct WorldStaticModelMesh {
    pub name: String,

    pub lod_surfaces: [Vec<WorldStaticModelSurface>; 4],

    pub lod_smc: Option<[[u8; 4]; 4]>,
    pub lod: Option<asset_model::ModelLodSelector>,
}

impl WorldStaticModelMesh {
    pub fn surface_materials(
        &self,
    ) -> impl Iterator<Item = Option<asset_core::MaterialIndex>> + '_ {
        self.lod_surfaces
            .iter()
            .flatten()
            .map(|surface| surface.material)
    }
}

#[derive(Debug)]
pub struct WorldStaticModelSurface {
    pub mesh: asset_core::TriangleMesh,

    pub material: Option<asset_core::MaterialIndex>,

    pub packed_vertices: Vec<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>,
    pub xsurface_plus_1: Option<u8>,
    pub xsurface_base_index: u16,
    pub xsurface_vert_offset: u16,
    pub collision: asset_world::XSurfaceCollisionPayload,
}

fn remap_model(model: asset_world::ModelMesh, map_ids: &[Option<usize>]) -> WorldStaticModelMesh {
    WorldStaticModelMesh {
        name: model.name,
        lod_smc: model.lod_smc,
        lod: model.lod,
        lod_surfaces: model.lod_surfaces.map(|lod| {
            lod.into_iter()
                .map(|surface| WorldStaticModelSurface {
                    mesh: surface.mesh,
                    material: surface
                        .material
                        .and_then(|id| map_ids.get(id).copied().flatten())
                        .map(asset_core::MaterialIndex::from_order),
                    packed_vertices: surface.packed_vertices,
                    xsurface_plus_1: surface.xsurface_plus_1,
                    xsurface_base_index: surface.xsurface_base_index,
                    xsurface_vert_offset: surface.xsurface_vert_offset,
                    collision: surface.collision,
                })
                .collect()
        }),
    }
}
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct SmodelMeshSurfaces {
    pub surfaces: Vec<(u32, Option<asset_core::MaterialIndex>)>,
    pub surfaces_by_lod: [Vec<(u32, Option<asset_core::MaterialIndex>)>; 4],

    pub vert_start: u32,
    pub vert_count: u32,
    pub vert_count_by_lod: [u32; 4],

    pub lod: Option<asset_model::ModelLodSelector>,

    pub xsurface_plus_1_by_lod: [Vec<Option<u8>>; 4],
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub enum PackedModelStatus {
    Ready,
    #[default]
    Empty,
    MissingRecords,
}
impl PackedModelStatus {
    pub fn refusal(self) -> &'static str {
        match self {
            Self::Ready => "packed model records unavailable",
            Self::Empty => "smodel plan has no vertices",
            Self::MissingRecords => "smodel packed vertex records missing or count-mismatched",
        }
    }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct CookedModelGeometry {
    pub status: PackedModelStatus,
    pub packed_share: Option<CookedRows<[u8; asset_iw4::size::GFX_PACKED_VERTEX]>>,
    pub packed_skip_surfaces: u32,
    pub meshes: Vec<SmodelMeshSurfaces>,
    pub upload_pending: bool,
    pub index_share: Option<CookedRows<u32>>,
    pub range_share: Option<Arc<Vec<(u32, u32)>>>,
    pub vert_range_share: Option<Arc<Vec<(u32, u32)>>>,
    pub smodel_vertex_count: u32,
    pub vertex_lighting_share: Option<CookedRows<[u8; 4]>>,
    pub draw_rows: asset_transport::cooked_bundle::CookedRows<asset_world::StaticDrawRow>,
}

impl CookedModelGeometry {
    fn validate(&self, name: &str, draw_product: bool) -> Result<(), String> {
        let vertices = self.smodel_vertex_count as usize;
        let indices = self
            .index_share
            .as_ref()
            .map_or(&[][..], CookedRows::as_slice);
        let ranges = self.range_share.as_deref().map_or(&[][..], Vec::as_slice);
        let vertex_ranges = self
            .vert_range_share
            .as_deref()
            .map_or(&[][..], Vec::as_slice);
        let lighting = self
            .vertex_lighting_share
            .as_ref()
            .map_or(&[][..], CookedRows::as_slice);
        let valid_status = match self.status {
            PackedModelStatus::Ready => self
                .packed_share
                .as_ref()
                .is_some_and(|rows| rows.len() == vertices && vertices != 0),
            PackedModelStatus::Empty => vertices == 0 && self.packed_share.is_none(),
            PackedModelStatus::MissingRecords => self.packed_share.is_none(),
        };
        let valid_ranges = ranges.len() == vertex_ranges.len()
            && ranges.iter().all(|&(start, count)| {
                (start as usize)
                    .checked_add(count as usize)
                    .is_some_and(|end| end <= indices.len())
            })
            && vertex_ranges.iter().all(|&(start, count)| {
                (start as usize)
                    .checked_add(count as usize)
                    .is_some_and(|end| end <= vertices)
            });
        let valid_draws = if draw_product && matches!(self.status, PackedModelStatus::Ready) {
            self.draw_rows.len() == ranges.len()
                && self
                    .draw_rows
                    .iter()
                    .zip(ranges)
                    .all(|(row, &(start, count))| {
                        row.first_index == start && row.index_count == count
                    })
        } else {
            self.draw_rows.is_empty()
        };
        if !valid_status
            || !valid_ranges
            || !valid_draws
            || lighting.len() != vertices
            || self
                .meshes
                .iter()
                .flat_map(|mesh| mesh.surfaces_by_lod.iter())
                .flatten()
                .any(|(surface, _)| *surface as usize >= ranges.len())
        {
            return Err(format!("invalid prepared {name} geometry"));
        }
        diag::info!(
            World,
            "prepared {name} geometry: vertices={} indices={} ranges={} mapped={}",
            vertices,
            indices.len(),
            ranges.len(),
            self.packed_share
                .as_ref()
                .is_some_and(|rows| rows.mapped().is_some())
        );
        Ok(())
    }
}

pub type PackedModelGeometry = (
    CookedModelGeometry,
    Vec<Vec<Option<asset_core::MaterialIndex>>>,
    Vec<Vec<asset_world::XSurfaceCollisionPayload>>,
    Vec<Option<usize>>,
    SmodelMarkVertices,
);

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct SmodelMarkVertices {
    pub positions: CookedRows<[f32; 3]>,
    pub normals: CookedRows<[f32; 3]>,
}

#[derive(Default)]
struct BuildMarks {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
}

struct SmodelCpuRows {
    count: usize,
    marks: Option<BuildMarks>,
}

impl SmodelCpuRows {
    fn len(&self) -> usize {
        self.count
    }
    fn is_empty(&self) -> bool {
        self.count == 0
    }
    fn truncate(&mut self, count: usize) {
        self.count = count;
        if let Some(marks) = &mut self.marks {
            marks.positions.truncate(count);
            marks.normals.truncate(count);
        }
    }
}

fn append_mesh_surface(
    mesh: &asset_core::TriangleMesh,
    vertices: &mut SmodelCpuRows,
    indices: &mut Vec<u32>,
    surface_ranges: &mut Vec<(u32, u32)>,
) -> Option<u32> {
    let positions = &mesh.positions;
    let normals = mesh.normals.as_deref();
    let mesh_indices = &mesh.indices;
    let index_count = mesh_indices.len();
    let n = positions.len();
    if n == 0 || index_count == 0 {
        return None;
    }
    if !mesh.indices_in_range() {
        return None;
    }
    let base = vertices.len() as u32;
    if let Some(marks) = &mut vertices.marks {
        marks.positions.extend_from_slice(positions);
        marks.normals.extend((0..n).map(|i| {
            normals
                .and_then(|a| a.get(i).copied())
                .unwrap_or([0.0, 0.0, 1.0])
        }));
    }
    vertices.count += n;
    let index_start = indices.len() as u32;
    indices.extend(mesh_indices.iter().map(|&i| base.saturating_add(i)));
    let range_idx = surface_ranges.len() as u32;
    surface_ranges.push((index_start, index_count as u32));
    Some(range_idx)
}

pub const UNIT_VERTEX_LIGHTING: [u8; 4] = [45, 45, 45, 255];

pub struct SmodelVertexLitCopy<'a> {
    pub mesh: usize,
    pub lighting: &'a [Vec<[u8; 4]>; 4],
}

fn pack_smodel_meshes(
    meshes: &[WorldStaticModelMesh],
    copies: &[SmodelVertexLitCopy<'_>],
    mark_geometry: bool,
) -> PackedModelGeometry {
    let mut plan = CookedModelGeometry::default();
    let mut vertices = SmodelCpuRows {
        count: 0,
        marks: mark_geometry.then(BuildMarks::default),
    };
    let mut indices = Vec::new();
    let mut surface_ranges = Vec::new();
    let mut vert_ranges = Vec::new();

    let mut mesh_authored: Vec<Vec<Option<asset_core::MaterialIndex>>> =
        Vec::with_capacity(meshes.len());
    let mut mesh_collision = Vec::with_capacity(meshes.len());
    let mut packed = Vec::new();
    let mut packed_ok = true;
    let mut match_surfaces = 0u32;
    let mut skip_surfaces = 0u32;
    let mut mark_collision_ready = 0u32;
    let mut mark_collision_missing = 0u32;
    let mut mark_collision_unavailable = 0u32;
    let mut skip_first: Option<String> = None;
    let mut vertex_lighting = Vec::new();
    let mut copy_meshes = Vec::with_capacity(copies.len());

    let jobs = meshes.iter().map(|model| (model, None)).chain(
        copies
            .iter()
            .filter_map(|copy| Some((meshes.get(copy.mesh)?, Some(copy.lighting)))),
    );
    for (model, lighting) in jobs {
        let rollback = (
            vertices.len(),
            indices.len(),
            surface_ranges.len(),
            packed.len(),
            match_surfaces,
            skip_surfaces,
        );
        let mut packed_row = SmodelMeshSurfaces {
            vert_start: packed.len() as u32,
            lod: model.lod,
            ..SmodelMeshSurfaces::default()
        };
        let mut authored_row = Vec::new();
        let mut collision_row = Vec::new();
        for lod in 0..4 {
            let lod_packed_start = packed.len() as u32;
            for surface in &model.lod_surfaces[lod] {
                packed_row.xsurface_plus_1_by_lod[lod].push(surface.xsurface_plus_1);
                authored_row.push(surface.material);
                let decoded_before = vertices.len();
                let packed_off = packed.len() as u32;
                let Some(range_idx) = append_mesh_surface(
                    &surface.mesh,
                    &mut vertices,
                    &mut indices,
                    &mut surface_ranges,
                ) else {
                    skip_surfaces = skip_surfaces.saturating_add(1);
                    if skip_first.is_none() {
                        skip_first = Some(format!("empty_ib:{}", model.name));
                    }
                    continue;
                };
                let decoded_count = vertices.len() - decoded_before;
                if surface.packed_vertices.len() != decoded_count {
                    vertices.truncate(decoded_before);
                    indices.truncate(surface_ranges[range_idx as usize].0 as usize);
                    surface_ranges.pop();
                    skip_surfaces = skip_surfaces.saturating_add(1);
                    if skip_first.is_none() {
                        skip_first = Some(format!(
                            "{} packed={} decoded={}",
                            model.name,
                            surface.packed_vertices.len(),
                            decoded_count
                        ));
                    }
                    continue;
                }
                debug_assert_eq!(range_idx as usize, vert_ranges.len());
                vert_ranges.push((packed_off, decoded_count as u32));
                packed_row.surfaces_by_lod[lod].push((range_idx, surface.material));
                if lod == 0 {
                    packed_row.surfaces.push((range_idx, surface.material));
                    match &surface.collision {
                        asset_world::XSurfaceCollisionPayload::Iw4(lists)
                            if lists.iter().all(|list| list.tree.is_some()) =>
                        {
                            mark_collision_ready = mark_collision_ready.saturating_add(1);
                        }
                        asset_world::XSurfaceCollisionPayload::Iw4(_) => {
                            mark_collision_missing = mark_collision_missing.saturating_add(1);
                        }
                        asset_world::XSurfaceCollisionPayload::Unavailable { .. } => {
                            mark_collision_unavailable =
                                mark_collision_unavailable.saturating_add(1);
                        }
                    }
                    collision_row.push(surface.collision.clone());
                }
                packed.extend_from_slice(&surface.packed_vertices);
                match_surfaces = match_surfaces.saturating_add(1);
            }
            packed_row.vert_count_by_lod[lod] =
                (packed.len() as u32).saturating_sub(lod_packed_start);
        }
        packed_row.vert_count = (packed.len() as u32).saturating_sub(packed_row.vert_start);
        match lighting {
            None => vertex_lighting.resize(packed.len(), UNIT_VERTEX_LIGHTING),
            Some(lighting)
                if (0..4).all(|lod| {
                    lighting[lod].len() == packed_row.vert_count_by_lod[lod] as usize
                }) =>
            {
                vertex_lighting.extend(lighting.iter().flatten().copied());
                copy_meshes.push(Some(plan.meshes.len()));
            }
            Some(_) => {
                vertices.truncate(rollback.0);
                indices.truncate(rollback.1);
                surface_ranges.truncate(rollback.2);
                vert_ranges.truncate(rollback.2);
                packed.truncate(rollback.3);
                match_surfaces = rollback.4;
                skip_surfaces = rollback.5;
                copy_meshes.push(None);
                continue;
            }
        }
        plan.meshes.push(packed_row);
        mesh_authored.push(authored_row);
        mesh_collision.push(collision_row);
    }
    packed_ok = packed_ok && packed.len() == vertices.len() && !packed.is_empty();
    plan.packed_skip_surfaces = skip_surfaces;
    plan.status = if packed_ok {
        plan.packed_share = Some(packed.into());
        PackedModelStatus::Ready
    } else if vertices.is_empty() {
        PackedModelStatus::Empty
    } else {
        PackedModelStatus::MissingRecords
    };
    plan.upload_pending = !vertices.is_empty() && !indices.is_empty();
    diag::info!(
        World,
        "smodel packed: verts={} packed={} match_surf={} skip_surf={} first_skip={} upload={} mark_collision=ready:{} missing:{} unavailable:{}",
        vertices.len(),
        plan.packed_share.as_ref().map_or(0, |rows| rows.len()),
        match_surfaces,
        skip_surfaces,
        skip_first.as_deref().unwrap_or("-"),
        u8::from(plan.upload_pending),
        mark_collision_ready,
        mark_collision_missing,
        mark_collision_unavailable,
    );
    plan.smodel_vertex_count = vertices.len() as u32;
    plan.index_share = Some(indices.into());
    plan.range_share = Some(Arc::new(surface_ranges));
    plan.vert_range_share = Some(Arc::new(vert_ranges));
    plan.vertex_lighting_share = Some(vertex_lighting.into());
    (
        plan,
        mesh_authored,
        mesh_collision,
        copy_meshes,
        vertices
            .marks
            .map(|marks| SmodelMarkVertices {
                positions: marks.positions.into(),
                normals: marks.normals.into(),
            })
            .unwrap_or_default(),
    )
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct PreparedStaticGeometry {
    pub packed: PackedModelGeometry,
    pub copy_slots: Vec<usize>,
}

pub struct PreparedStaticModels {
    pub meshes: Vec<WorldStaticModelMesh>,
    pub geometry: PreparedStaticGeometry,
}

const GEOMETRY_KIND: &str = "prepared_model_geometry";

fn geometry_key(
    map_key: Option<&str>,
    map_ids: &[Option<usize>],
    materials: &asset_material::GpuMaterialTable,
    lane: &str,
) -> Option<String> {
    let map_key = map_key?;
    let mut ids = Vec::with_capacity(map_ids.len() * 16);
    for id in map_ids {
        let row = id.and_then(|id| materials.materials.get(id));
        ids.extend_from_slice(&id.map_or(u64::MAX, |id| id as u64).to_le_bytes());
        ids.extend_from_slice(
            &row.map_or(asset_world::NO_MATERIAL, |row| row.material_id)
                .to_le_bytes(),
        );
        ids.extend_from_slice(
            &row.map_or(asset_world::NO_MATERIAL, |row| row.technique_set_id)
                .to_le_bytes(),
        );
    }
    Some(asset_transport::artifact_cache::cooked_key(
        "prepared_model_geometry_v1",
        &[map_key.as_bytes(), lane.as_bytes(), &ids],
    ))
}

fn load_or_prepare_geometry<T: serde::Serialize + serde::de::DeserializeOwned>(
    key: Option<&str>,
    build: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let open = |key: &str| -> Option<T> {
        let data = MappedCache::open(GEOMETRY_KIND, key)?;
        bincode::deserialize(&data).ok()
    };
    if let Some(key) = key
        && let Some(geometry) = open(key)
    {
        return Ok(geometry);
    }
    if asset_transport::iwpack::selected_pack_active() {
        return Err("selected iwpack lacks prepared model geometry; recook required".into());
    }
    let geometry = build()?;
    if let Some(key) = key {
        let write = asset_transport::cache_put_with(GEOMETRY_KIND, key, |out| {
            bincode::serialize_into(out, &geometry).map_err(std::io::Error::other)
        });
        if write.is_ok()
            && let Some(mapped) = open(key)
        {
            return Ok(mapped);
        }
        if asset_transport::iwpack::recording() {
            return Err(format!("could not publish prepared model geometry {key}"));
        }
    } else if asset_transport::iwpack::recording() {
        return Err("composed map does not admit a prepared model geometry key".into());
    }
    Ok(geometry)
}

pub(crate) fn prepare_static_models(
    meshes: Vec<asset_world::ModelMesh>,
    placements: &[Option<asset_world::StaticModelPlacement>],
    samples: &[asset_model::SmodelLightingSample],
    map_ids: &[Option<usize>],
    materials: &asset_material::GpuMaterialTable,
    map_key: Option<&str>,
) -> Result<PreparedStaticModels, String> {
    let meshes: Vec<_> = meshes
        .into_iter()
        .map(|mesh| remap_model(mesh, map_ids))
        .collect();
    let key = geometry_key(map_key, map_ids, materials, "static");
    let geometry = load_or_prepare_geometry(key.as_deref(), || {
        let mut slot_vertex_lighting = vec![None; placements.len()];
        for sample in samples {
            if let Some(slot) = slot_vertex_lighting.get_mut(sample.authored_slot) {
                slot.clone_from(&sample.vertex_lighting);
            }
        }
        let copy_slots: Vec<_> = (0..placements.len())
            .filter(|&slot| {
                slot_vertex_lighting[slot].is_some()
                    && placements[slot].is_some_and(|instance| instance.mesh < meshes.len())
            })
            .collect();
        let copies: Vec<_> = copy_slots
            .iter()
            .filter_map(|&slot| {
                Some(SmodelVertexLitCopy {
                    mesh: placements[slot]?.mesh,
                    lighting: slot_vertex_lighting[slot].as_deref()?,
                })
            })
            .collect();
        let mut packed = pack_smodel_meshes(&meshes, &copies, true);
        let geometry = &mut packed.0;
        if let Some(vertices) = &geometry.packed_share {
            let ranges = geometry
                .range_share
                .as_deref()
                .map_or(&[][..], Vec::as_slice);
            let indices = geometry
                .index_share
                .as_ref()
                .map_or(&[][..], CookedRows::as_slice);
            let mut ids = vec![[asset_world::NO_MATERIAL; 2]; ranges.len()];
            for &(surface, material) in geometry
                .meshes
                .iter()
                .flat_map(|mesh| mesh.surfaces_by_lod.iter())
                .flatten()
            {
                if let Some(slot) = ids.get_mut(surface as usize) {
                    *slot = material
                        .and_then(|id| materials.materials.get(id.order()))
                        .map_or([asset_world::NO_MATERIAL; 2], |row| {
                            [row.material_id, row.technique_set_id]
                        });
                }
            }
            geometry.draw_rows = asset_world::static_draw_rows(vertices, indices, ranges, &ids)?;
        }
        Ok(PreparedStaticGeometry { packed, copy_slots })
    })?;
    let (ref model, ref authored, ref collision, ref copies, ref marks) = geometry.packed;
    model.validate("static-model", true)?;
    if model.meshes.len() != authored.len()
        || model.meshes.len() != collision.len()
        || marks.positions.len() != model.smodel_vertex_count as usize
        || marks.normals.len() != model.smodel_vertex_count as usize
        || geometry.copy_slots.len() != copies.len()
        || geometry
            .copy_slots
            .iter()
            .any(|&slot| slot >= placements.len())
        || copies
            .iter()
            .flatten()
            .any(|&mesh| mesh >= model.meshes.len())
    {
        return Err("invalid prepared static-model metadata".into());
    }
    Ok(PreparedStaticModels { meshes, geometry })
}

pub struct PreparedSkyModels {
    pub worlds: Vec<usize>,
    pub meshes: Vec<WorldStaticModelMesh>,
    pub geometry: CookedModelGeometry,
}

pub(crate) fn prepare_sky_models(
    draw: &mut asset_world::WorldDraw,
    map_ids: &[Option<usize>],
    materials: &asset_material::GpuMaterialTable,
    map_key: Option<&str>,
) -> Result<PreparedSkyModels, String> {
    let (worlds, meshes): (Vec<_>, Vec<_>) = draw
        .sky_model
        .take()
        .map(|sky| (0, sky))
        .into_iter()
        .chain(
            draw.atlas_layers
                .iter_mut()
                .filter_map(|layer| layer.sky_model.take().map(|sky| (layer.world, sky))),
        )
        .map(|(world, mesh)| (world, remap_model(mesh, map_ids)))
        .unzip();
    let key = geometry_key(map_key, map_ids, materials, "sky");
    let geometry = load_or_prepare_geometry(key.as_deref(), || {
        let (geometry, _, _, _, _) = pack_smodel_meshes(&meshes, &[], false);
        Ok(geometry)
    })?;
    geometry.validate("sky", false)?;
    if geometry.meshes.len() != meshes.len() {
        return Err("invalid prepared sky metadata".into());
    }
    Ok(PreparedSkyModels {
        worlds,
        meshes,
        geometry,
    })
}
