use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use glam::{Mat3, Quat, Vec3};
use serde_json::{Map, Value, json};

use assets::PreparedWorld;
use asset_material::{AuthoredMaterial, MaterialCullFace, MaterialDrawMode, TS_COLOR_MAP};
use asset_world::StaticModelPlacement;

const INCHES_TO_METERS: f32 = 0.0254;
const NORMAL_DECODE_SCALE: [f32; 2] = [4.08, 4.06452];
const NORMAL_DECODE_BIAS: [f32; 2] = [-2.08, -2.06452];
type PlacementTrs = ([f32; 3], [f32; 4], [f32; 3]);

fn decoded_image_top_level_rgba8(
    image: &asset_material::TextureData,
) -> Result<(u32, u32, Vec<u8>), String> {
    asset_material::decode_texture_top_level_rgba8(
        &image.texture_descriptor,
        image.data.as_deref(),
    )
}

fn decode_dxt5nm_xy(rgba: [f32; 4]) -> [f32; 2] {
    [
        rgba[3] * NORMAL_DECODE_SCALE[0] + NORMAL_DECODE_BIAS[0],
        rgba[1] * NORMAL_DECODE_SCALE[1] + NORMAL_DECODE_BIAS[1],
    ]
}

fn world_batch_meshes(draw: &asset_world::WorldDraw) -> Vec<asset_core::TriangleMesh> {
    let positions = draw.positions.as_slice();
    let normals = draw.normals.as_slice();
    let tangents = draw.tangents.as_slice();
    let colors = draw.colors.as_slice();
    let texture_uvs = draw.texture_uvs.as_slice();
    let lightmap_uvs = draw.lightmap_uvs.as_slice();
    let packed_indices = draw.packed_indices.as_slice();
    let has_normals = normals.len() == positions.len();
    let has_tangents = tangents.len() == positions.len();
    let has_colors = colors.len() == positions.len();
    let has_uv0 = texture_uvs.len() == positions.len();
    let has_uv1 = lightmap_uvs.len() == positions.len();

    let mut per_batch_indices: Vec<Vec<u32>> = vec![Vec::new(); draw.batches.len()];
    for (&(start, count), &(batch_idx, _, _)) in draw
        .surface_index_ranges
        .iter()
        .zip(draw.surface_batch_ranges.iter())
    {
        if count == 0 {
            continue;
        }
        let Some(end) = start.checked_add(count) else {
            continue;
        };
        let Some(slice) = packed_indices.get(start as usize..end as usize) else {
            continue;
        };
        if let Some(target) = per_batch_indices.get_mut(batch_idx) {
            target.extend_from_slice(slice);
        }
    }

    per_batch_indices
        .into_iter()
        .map(|raw_indices| {
            let mut remap: HashMap<u32, u32> = HashMap::new();
            let mut out_positions = Vec::new();
            let mut out_normals = has_normals.then(Vec::new);
            let mut out_tangents = has_tangents.then(Vec::new);
            let mut out_colors = has_colors.then(Vec::new);
            let mut out_uv0 = has_uv0.then(Vec::new);
            let mut out_uv1 = has_uv1.then(Vec::new);
            let mut out_indices = Vec::with_capacity(raw_indices.len());
            for idx in raw_indices {
                let src = idx as usize;
                if src >= positions.len() {
                    continue;
                }
                let local = *remap.entry(idx).or_insert_with(|| {
                    let next = out_positions.len() as u32;
                    out_positions.push(positions[src]);
                    if let Some(v) = out_normals.as_mut() {
                        v.push(normals[src]);
                    }
                    if let Some(v) = out_tangents.as_mut() {
                        v.push(tangents[src]);
                    }
                    if let Some(v) = out_colors.as_mut() {
                        v.push(colors[src]);
                    }
                    if let Some(v) = out_uv0.as_mut() {
                        v.push(texture_uvs[src]);
                    }
                    if let Some(v) = out_uv1.as_mut() {
                        v.push(lightmap_uvs[src]);
                    }
                    next
                });
                out_indices.push(local);
            }
            asset_core::TriangleMesh {
                positions: out_positions,
                normals: out_normals,
                tangents: out_tangents,
                colors: out_colors,
                uv0: out_uv0,
                uv1: out_uv1,
                indices: out_indices,
            }
        })
        .collect()
}

#[derive(Debug)]
pub struct GltfExportSummary {
    pub scene: PathBuf,
    pub primitives: u64,
    pub triangles: u64,
    pub placements: u64,
    pub materials: u64,
    pub images: u64,
    pub refusals: BTreeMap<&'static str, u64>,
    pub projections: BTreeMap<&'static str, u64>,
}

impl GltfExportSummary {
    pub fn report_line(&self) -> String {
        format!(
            "glTF P1a: primitives={} triangles={} placements={} materials={} images={} refusals={:?} projections={:?}",
            self.primitives,
            self.triangles,
            self.placements,
            self.materials,
            self.images,
            self.refusals,
            self.projections,
        )
    }
}

pub fn export_prepared_world_gltf(
    artifacts: &Path,
    map: &str,
    world: PreparedWorld,
    materials: &assets::MatchMaterials,
) -> Result<GltfExportSummary, String> {
    export_gltf(artifacts, map, &world, materials, None)
}

pub fn export_prepared_scene_gltf(
    artifacts: &Path,
    map: &str,
    prepared: &assets::PreparedMatch,
) -> Result<GltfExportSummary, String> {
    export_gltf(
        artifacts,
        map,
        &prepared.world,
        &prepared.materials,
        Some(prepared),
    )
}

fn export_gltf(
    artifacts: &Path,
    map: &str,
    world: &PreparedWorld,
    materials: &assets::MatchMaterials,
    scene_assets: Option<&assets::PreparedMatch>,
) -> Result<GltfExportSummary, String> {
    let draw = world
        .draw
        .as_ref()
        .ok_or_else(|| "PreparedWorld has no GfxWorld draw product".to_owned())?;
    let export_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock before unix epoch: {error}"))?
        .as_millis();
    let output = artifacts
        .join("exports")
        .join(safe_name(map))
        .join(format!("p1a-{export_id}"));

    let mut out = GltfBuilder {
        scene_preview: scene_assets.is_some(),
        ..Default::default()
    };
    let world_node = out.add_world(draw, materials)?;
    let mut model_meshes = Vec::with_capacity(world.static_model_meshes.len());
    for model in &world.static_model_meshes {
        model_meshes.push(out.add_model(model, materials));
    }

    let mut placement_nodes = Vec::new();
    for (slot, placement) in world.static_model_instances.iter().enumerate() {
        let Some(placement) = placement else {
            out.refuse("PlacementModelUnavailable");
            continue;
        };
        let Some(Some(mesh)) = model_meshes.get(placement.mesh) else {
            out.refuse("PlacementModelUnavailable");
            continue;
        };
        match placement_trs(placement) {
            Ok((translation, rotation, scale)) => {
                let model = &world.static_model_meshes[placement.mesh];
                let node = out.nodes.len();
                out.nodes.push(json!({
                    "name": format!("{}#slot-{slot:06}", model.name),
                    "mesh": mesh,
                    "translation": translation,
                    "rotation": rotation,
                    "scale": scale,
                    "extras": {"iw4l": {
                        "authored_slot": slot,
                        "model": model.name,
                        "cull_distance": placement.cull_dist,
                        "reflection_probe_index": placement.reflection_probe_index,
                        "primary_light_index": placement.primary_light_index,
                        "flags": placement.flags,
                    }},
                }));
                placement_nodes.push(node);
                out.placements += 1;
            }
            Err(reason) => out.refuse(reason),
        }
    }

    let static_group = out.nodes.len();
    out.nodes.push(json!({
        "name": "StaticModels",
        "children": placement_nodes,
    }));
    let root = out.nodes.len();
    out.nodes.push(json!({
        "name": map,
        "children": [world_node, static_group],
    }));
    if out.primitives == 0 {
        return Err(format!(
            "no glTF primitive survived P1a policy; refusals={:?}",
            out.refusals
        ));
    }

    let stage = scene_assets.map(|prepared| out.scene_data(draw, prepared));
    let document = json!({
        "asset": {"version": "2.0", "generator": "iw4l P1a semantic exporter"},
        "scene": 0,
        "scenes": [{"name": map, "nodes": [root]}],
        "nodes": out.nodes,
        "meshes": out.meshes,
        "materials": out.materials,
        "textures": out.textures,
        "images": out.images,
        "samplers": out.samplers,
        "accessors": out.accessors,
        "bufferViews": out.buffer_views,
        "buffers": [{"uri": "scene.bin", "byteLength": out.bin.len()}],
    });

    fs::create_dir_all(output.join("textures"))
        .map_err(|error| format!("create {}: {error}", output.display()))?;
    fs::write(output.join("scene.bin"), &out.bin)
        .map_err(|error| format!("write scene.bin: {error}"))?;
    for image in &out.pending_images {
        write_png(&output.join("textures").join(&image.file_name), image)?;
    }
    let gltf = serde_json::to_vec_pretty(&document)
        .map_err(|error| format!("serialize scene.gltf: {error}"))?;
    let scene = output.join("scene.gltf");
    fs::write(&scene, gltf).map_err(|error| format!("write {}: {error}", scene.display()))?;
    if let Some(stage) = stage {
        let stage =
            serde_json::to_vec(&stage).map_err(|error| format!("serialize stage: {error}"))?;
        fs::write(output.join("stage.json"), stage)
            .map_err(|error| format!("write stage.json: {error}"))?;
    }

    Ok(GltfExportSummary {
        scene,
        primitives: out.primitives,
        triangles: out.triangles,
        placements: out.placements,
        materials: out.materials.len() as u64,
        images: out.images.len() as u64,
        refusals: out.refusals,
        projections: out.projections,
    })
}

#[derive(Default)]
struct GltfBuilder {
    scene_preview: bool,
    bin: Vec<u8>,
    buffer_views: Vec<Value>,
    accessors: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
    materials: Vec<Value>,
    textures: Vec<Value>,
    images: Vec<Value>,
    samplers: Vec<Value>,
    pending_images: Vec<PendingImage>,
    material_cache: HashMap<usize, Result<usize, &'static str>>,
    texture_cache: HashMap<(usize, u8), usize>,
    image_cache: HashMap<usize, usize>,
    sampler_cache: HashMap<u8, usize>,
    refusals: BTreeMap<&'static str, u64>,
    projections: BTreeMap<&'static str, u64>,
    primitives: u64,
    triangles: u64,
    placements: u64,
}

impl GltfBuilder {
    fn scene_data(
        &mut self,
        draw: &asset_world::WorldDraw,
        prepared: &assets::PreparedMatch,
    ) -> Value {
        let materials = &prepared.materials.population;
        let mut kits = Vec::new();
        let mut models = BTreeMap::new();
        let body_kits = prepared.bodies.kits();
        for (side, kit) in [("allies", &body_kits.allies), ("axis", &body_kits.axis)] {
            let Some(kit) = kit else { continue };
            kits.push(json!({"side": side, "body": kit.body, "head": kit.head, "arms": kit.arms}));
            for name in std::iter::once(&kit.body).chain(&kit.head).chain(&kit.arms) {
                if let Some(entry) = prepared.bodies.get(name) {
                    models.entry(name.clone()).or_insert_with(|| {
                        self.stage_mesh(&entry.skel, &entry.material_keys, materials)
                    });
                }
            }
        }
        let featured = [
            "ksg",
            "fal",
            "galil",
            "m79",
            "china_lake",
            "l96",
            "xm25",
            "ak47",
            "rpg",
        ];
        let mut hands = BTreeMap::new();
        for family in [
            asset_core::FamilyId::IW4,
            asset_core::FamilyId::new("t5"),
            asset_core::FamilyId::new("iw5"),
        ] {
            if let Some(entry) = prepared.fpv_meshes.hands_in(family) {
                hands.insert(family.as_str(), entry.skel.name.as_str());
                models.entry(entry.skel.name.clone()).or_insert_with(|| {
                    self.stage_mesh(&entry.skel, &entry.material_keys, materials)
                });
            }
        }
        for index in 0..prepared.fpv_meshes.len() {
            let Some(entry) = prepared.fpv_meshes.get_at(index) else {
                continue;
            };
            let skel = &entry.skel;
            if featured.iter().any(|name| skel.name.contains(name)) {
                models
                    .entry(skel.name.clone())
                    .or_insert_with(|| self.stage_mesh(skel, &entry.material_keys, materials));
            }
        }
        let lights: Vec<_> = draw
            .primary_lights
            .iter()
            .map(|light| {
                json!({
                    "sun": light.is_sun,
                    "type":light.light_type,
                    "color":light.color,
                    "direction":light.direction,
                    "origin":light.origin,
                    "radius": light.radius,
                    "cos_outer":light.cos_outer,
                    "cos_inner":light.cos_inner,
                    "definition": light.def_name,
                    "shadows": light.can_cast_shadow
                })
            })
            .collect();
        let worlds: Vec<_> = draw
            .atlas_layers
            .iter()
            .map(|layer| {
                json!({
                    "world":layer.world,
                    "surface_base":layer.surface_base,
                    "surface_count":layer.surface_count,
                    "static_model_base":layer.smodel_base
                })
            })
            .collect();
        json!({"schema":1,"lights":lights,"atlas_worlds":worlds,"kits":kits,"hands":hands,"models":models})
    }

    fn stage_mesh(
        &mut self,
        skel: &asset_model::ModelSkel,
        material_keys: &[Option<asset_core::MaterialKey>],
        materials: &asset_material::MaterialDefinitions,
    ) -> Value {
        let surfaces: Vec<_> = skel
            .surfaces_for_lod(0)
            .map(|surface| {
                let (start, count) = skel.surface_index_ranges[surface];
                let material = material_keys
                    .get(surface)
                    .and_then(Option::as_ref)
                    .and_then(|key| {
                        materials
                            .materials
                            .iter()
                            .position(|row| row.name == key.name)
                    })
                    .and_then(|canonical| self.material(canonical, materials).ok());
                json!({"start":start,"count":count,"material":material})
            })
            .collect();
        let bones: Vec<_> = skel.bones.iter().enumerate().map(|(i,bone)| {
            json!({"name":skel.bone_names.get(i),"parent":skel.parent_of(i),"quat":bone.quat,"origin":bone.trans})
        }).collect();
        let skin: Vec<_> = skel
            .vert_skin
            .iter()
            .map(|row| {
                let extra = [1, 2, 3].map(|i| {
                    if row.weight_is_nonzero(i) {
                        f32::from(row.extra_weight(i)) / 65535.
                    } else {
                        0.
                    }
                });
                let first = if row.primary_is_zero() {
                    0.
                } else {
                    1. - extra.iter().sum::<f32>()
                };
                (row.bones, [first.max(0.), extra[0], extra[1], extra[2]])
            })
            .collect();
        json!({"vertices":skel.positions.as_ref(),"indices":skel.indices.as_ref(),
            "uv":skel.uvs().collect::<Vec<_>>(), "surfaces":surfaces,"bones":bones,"skin":skin})
    }

    fn add_world(
        &mut self,
        draw: &asset_world::WorldDraw,
        materials: &assets::MatchMaterials,
    ) -> Result<usize, String> {
        let batch_meshes = world_batch_meshes(draw);
        let mut primitives = Vec::new();
        for (batch, mesh) in draw.batches.iter().zip(batch_meshes.iter()) {
            let Some(material) = canonical_material(batch.material, &materials.map_ids) else {
                self.refuse("MaterialUnbound");
                continue;
            };
            let material = match self.material(material, &materials.population) {
                Ok(material) => material,
                Err(reason) => {
                    self.refuse(reason);
                    continue;
                }
            };
            match self.primitive(mesh, material) {
                Ok(primitive) => primitives.push(primitive),
                Err(reason) => self.refuse(reason),
            }
        }
        if primitives.is_empty() {
            return Err(format!(
                "world has no P1a-exportable primitive; refusals={:?}",
                self.refusals
            ));
        }
        let mesh = self.meshes.len();
        self.meshes
            .push(json!({"name": "World", "primitives": primitives}));
        let node = self.nodes.len();
        self.nodes.push(json!({"name": "World", "mesh": mesh}));
        Ok(node)
    }

    fn add_model(
        &mut self,
        model: &asset_world::ModelMesh,
        materials: &assets::MatchMaterials,
    ) -> Option<usize> {
        let mut primitives = Vec::new();
        for surface in model.surfaces() {
            let Some(material) = canonical_material(surface.material, &materials.map_ids) else {
                self.refuse("MaterialUnbound");
                continue;
            };
            let material = match self.material(material, &materials.population) {
                Ok(material) => material,
                Err(reason) => {
                    self.refuse(reason);
                    continue;
                }
            };
            match self.primitive(&surface.mesh, material) {
                Ok(primitive) => primitives.push(primitive),
                Err(reason) => self.refuse(reason),
            }
        }
        if primitives.is_empty() {
            return None;
        }
        let mesh = self.meshes.len();
        self.meshes
            .push(json!({"name": model.name, "primitives": primitives}));
        Some(mesh)
    }

    fn primitive(
        &mut self,
        mesh: &asset_core::TriangleMesh,
        material: usize,
    ) -> Result<Value, &'static str> {
        let positions = &mesh.positions;
        if positions.is_empty() {
            return Err("GeometryAttributeMissing");
        }
        let indices = &mesh.indices;
        if indices.is_empty() || indices.len() % 3 != 0 {
            return Err("GeometryIndexInvalid");
        }
        if !mesh.indices_in_range() {
            return Err("GeometryIndexOutOfRange");
        }

        let positions = positions
            .iter()
            .copied()
            .map(convert_position)
            .collect::<Vec<_>>();
        if !positions.iter().flatten().all(|value| value.is_finite()) {
            return Err("GeometryNonFinite");
        }
        let mut attributes = Map::new();
        attributes.insert(
            "POSITION".into(),
            json!(self.vec3_accessor(&positions, true)),
        );

        if let Some(values) = mesh.normals.as_deref() {
            require_count(values.len(), positions.len())?;
            let mut converted = Vec::with_capacity(values.len());
            for &value in values {
                converted.push(convert_direction(value)?);
            }
            attributes.insert(
                "NORMAL".into(),
                json!(self.vec3_accessor(&converted, false)),
            );
        }
        if let Some(values) = mesh.tangents.as_deref() {
            require_count(values.len(), positions.len())?;
            let mut converted = Vec::with_capacity(values.len());
            for &[x, y, z, w] in values {
                if !w.is_finite() {
                    return Err("GeometryNonFinite");
                }
                let [x, y, z] = convert_direction([x, y, z])?;
                converted.push([x, y, z, w]);
            }
            attributes.insert("TANGENT".into(), json!(self.vec4_accessor(&converted)));
        }
        if let Some(values) = mesh.uv0.as_deref() {
            require_count(values.len(), positions.len())?;
            if !values.iter().flatten().all(|value| value.is_finite()) {
                return Err("GeometryNonFinite");
            }
            attributes.insert("TEXCOORD_0".into(), json!(self.vec2_accessor(values)));
        }
        if let Some(values) = mesh.colors.as_deref() {
            require_count(values.len(), positions.len())?;
            if !values.iter().flatten().all(|value| value.is_finite()) {
                return Err("GeometryNonFinite");
            }
            attributes.insert("COLOR_0".into(), json!(self.vec4_accessor(values)));
        }

        let mut index_values = indices.clone();
        // Game surfaces use clockwise front faces. glTF uses counterclockwise.
        for triangle in index_values.as_chunks_mut::<3>().0 {
            triangle.swap(1, 2);
        }
        let index_accessor = self.index_accessor(&index_values);
        self.primitives += 1;
        self.triangles += (index_values.len() / 3) as u64;
        Ok(json!({
            "attributes": attributes,
            "indices": index_accessor,
            "material": material,
            "mode": 4,
        }))
    }

    fn material(
        &mut self,
        canonical: usize,
        catalog: &asset_material::MaterialDefinitions,
    ) -> Result<usize, &'static str> {
        if let Some(cached) = self.material_cache.get(&canonical) {
            return *cached;
        }
        let result = self.build_material(canonical, catalog);
        self.material_cache.insert(canonical, result);
        result
    }

    fn build_material(
        &mut self,
        canonical: usize,
        catalog: &asset_material::MaterialDefinitions,
    ) -> Result<usize, &'static str> {
        let material = catalog.materials.get(canonical).ok_or("MaterialUnbound")?;
        let (alpha_mode, alpha_cutoff, coverage_exact) = match material.agreed_draw_mode() {
            Some(MaterialDrawMode::Opaque) => ("OPAQUE", None, true),
            Some(MaterialDrawMode::AlphaTest { .. }) => (
                "MASK",
                Some(
                    material
                        .agreed_alpha_test_cutoff()
                        .flatten()
                        .ok_or("MaterialStateDisagreement")?,
                ),
                true,
            ),
            Some(MaterialDrawMode::Blend) => ("BLEND", None, false),
            Some(_) => return Err("MaterialBlendUnsupported"),
            // IW world techniques encode their first blended colour layer as b0c0.
            // Shadow/depth passes can disagree with the colour pass about coverage.
            None if material.technique_set.as_str().starts_with("wc_")
                && material
                    .technique_set
                    .as_str()
                    .split('_')
                    .any(|s| s.starts_with("b0c0")) =>
            {
                ("BLEND", None, false)
            }
            None => match material.agreed_alpha_test_cutoff() {
                Some(Some(cutoff)) => ("MASK", Some(cutoff), false),
                _ => ("OPAQUE", None, false),
            },
        };
        let (double_sided, cull_exact) = match material.cull_face() {
            Some(MaterialCullFace::Back) => (false, true),
            Some(MaterialCullFace::None) => (true, true),
            Some(MaterialCullFace::Front) => return Err("MaterialCullFrontUnsupported"),
            None => (true, false),
        };
        let binding = match single_color_binding(material) {
            Ok(binding) => Some(binding),
            Err(error) if self.scene_preview => {
                self.project(error);
                material
                    .textures
                    .iter()
                    .find(|binding| binding.semantic == TS_COLOR_MAP && binding.image.is_some())
            }
            Err(error) => return Err(error),
        };
        let texture = binding
            .and_then(|binding| binding.image.map(|image| (image, binding.sampler_state)))
            .ok_or("MaterialImageUnavailable")
            .and_then(|(image, sampler)| self.texture(image, sampler, catalog));
        let texture = match texture {
            Ok(texture) => Some(texture),
            Err(error) if self.scene_preview => {
                self.project(error);
                None
            }
            Err(error) => return Err(error),
        };
        let transform = format!("{:?}", material.color_map_transform()).to_lowercase();
        self.project("MaterialPbrPreview");
        if !coverage_exact {
            self.project(if alpha_mode == "BLEND" {
                "MaterialCoverageBlendPreview"
            } else {
                "MaterialCoverageOpaquePreview"
            });
        }
        if !cull_exact {
            self.project("MaterialDoubleSidedPreview");
        }
        if binding.is_some_and(|binding| binding.sampler_state & 0b111 >= 3) {
            self.project("SamplerAnisotropyUnrepresented");
        }

        let index = self.materials.len();
        let mut value = json!({
            "name": material.name.as_str(),
            "pbrMetallicRoughness": {
                "metallicFactor": 0.0,
                "roughnessFactor": 1.0,
            },
            "alphaMode": alpha_mode,
            "doubleSided": double_sided,
            "extras": {"iw4l": {
                "source_catalog_index": canonical,
                "source_name": material.name.as_str(),
                "technique_set": material.technique_set.as_str(),
                "draw_mode": format!("{:?}", material.agreed_draw_mode()),
                "cull": format!("{:?}", material.cull_face()),
                "color_transform": transform,
                "sampler_state": binding.map(|binding| binding.sampler_state),
                "coverage_exact": coverage_exact,
                "cull_exact": cull_exact,
                "exact": false,
                "projection": "P1a base-colour preview; IW shader response is not represented",
            }},
        });
        if let Some(texture) = texture {
            value["pbrMetallicRoughness"]["baseColorTexture"] = json!({"index": texture});
        } else {
            value["pbrMetallicRoughness"]["baseColorFactor"] = json!([0.38, 0.36, 0.33, 1.0]);
        }
        if let Some(cutoff) = alpha_cutoff {
            value["alphaCutoff"] = json!(cutoff);
        }
        self.materials.push(value);
        Ok(index)
    }

    fn texture(
        &mut self,
        image_index: usize,
        sampler_state: u8,
        catalog: &asset_material::MaterialDefinitions,
    ) -> Result<usize, &'static str> {
        if let Some(&texture) = self.texture_cache.get(&(image_index, sampler_state)) {
            return Ok(texture);
        }
        let source = catalog
            .images
            .get(image_index)
            .ok_or("MaterialImageUnavailable")?;
        let decoded = source.decoded.as_ref().ok_or("MaterialImageUnavailable")?;
        let image = if let Some(&image) = self.image_cache.get(&image_index) {
            image
        } else {
            let (width, height, pixels) = decoded_image_top_level_rgba8(decoded)
                .map_err(|_| "MaterialImageUnsupported")?;
            let file_name = format!("{}-{image_index:06}.png", safe_name(source.name.as_str()));
            let image = self.images.len();
            self.images.push(json!({
                "name": source.name.as_str(),
                "uri": format!("textures/{file_name}"),
            }));
            self.pending_images.push(PendingImage {
                file_name,
                width,
                height,
                pixels,
            });
            self.image_cache.insert(image_index, image);
            image
        };
        let sampler = if let Some(&sampler) = self.sampler_cache.get(&sampler_state) {
            sampler
        } else {
            let sampler = self.samplers.len();
            self.samplers.push(sampler_json(sampler_state)?);
            self.sampler_cache.insert(sampler_state, sampler);
            sampler
        };
        let texture = self.textures.len();
        self.textures.push(json!({
            "name": source.name.as_str(),
            "source": image,
            "sampler": sampler,
        }));
        self.texture_cache
            .insert((image_index, sampler_state), texture);
        Ok(texture)
    }

    fn vec2_accessor(&mut self, values: &[[f32; 2]]) -> usize {
        self.float_accessor(values.iter().flatten().copied(), values.len(), "VEC2", None)
    }

    fn vec3_accessor(&mut self, values: &[[f32; 3]], bounds: bool) -> usize {
        let min_max = bounds.then(|| vec3_bounds(values));
        self.float_accessor(
            values.iter().flatten().copied(),
            values.len(),
            "VEC3",
            min_max,
        )
    }

    fn vec4_accessor(&mut self, values: &[[f32; 4]]) -> usize {
        self.float_accessor(values.iter().flatten().copied(), values.len(), "VEC4", None)
    }

    fn float_accessor(
        &mut self,
        values: impl Iterator<Item = f32>,
        count: usize,
        kind: &'static str,
        min_max: Option<([f32; 3], [f32; 3])>,
    ) -> usize {
        self.align_bin();
        let offset = self.bin.len();
        for value in values {
            self.bin.extend_from_slice(&value.to_le_bytes());
        }
        let view = self.push_view(offset, self.bin.len() - offset, 34962);
        let accessor = self.accessors.len();
        let mut value = json!({
            "bufferView": view,
            "componentType": 5126,
            "count": count,
            "type": kind,
        });
        if let Some((min, max)) = min_max {
            value["min"] = json!(min);
            value["max"] = json!(max);
        }
        self.accessors.push(value);
        accessor
    }

    fn index_accessor(&mut self, values: &[u32]) -> usize {
        let min = values
            .iter()
            .copied()
            .min()
            .expect("primitive rejects empty index buffers");
        let max = values
            .iter()
            .copied()
            .max()
            .expect("primitive rejects empty index buffers");
        self.align_bin();
        let offset = self.bin.len();
        for &value in values {
            self.bin.extend_from_slice(&value.to_le_bytes());
        }
        let view = self.push_view(offset, self.bin.len() - offset, 34963);
        let accessor = self.accessors.len();
        self.accessors.push(json!({
            "bufferView": view,
            "componentType": 5125,
            "count": values.len(),
            "type": "SCALAR",
            "min": [min],
            "max": [max],
        }));
        accessor
    }

    fn align_bin(&mut self) {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
    }

    fn push_view(&mut self, offset: usize, len: usize, target: u32) -> usize {
        let index = self.buffer_views.len();
        self.buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": len,
            "target": target,
        }));
        index
    }

    fn refuse(&mut self, reason: &'static str) {
        *self.refusals.entry(reason).or_default() += 1;
    }

    fn project(&mut self, reason: &'static str) {
        *self.projections.entry(reason).or_default() += 1;
    }
}

struct PendingImage {
    file_name: String,
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

fn canonical_material(local: Option<usize>, remap: &[Option<usize>]) -> Option<usize> {
    remap.get(local?).copied().flatten()
}

fn single_color_binding(
    material: &AuthoredMaterial,
) -> Result<&asset_material::MaterialTextureBinding, &'static str> {
    let mut bindings = material
        .textures
        .iter()
        .filter(|binding| binding.semantic == TS_COLOR_MAP);
    let binding = bindings.next().ok_or("MaterialColorMapUnavailable")?;
    if bindings.next().is_some() {
        // T6 layers additional color samplers alongside its primary colorMap.
        let mut primary = material
            .textures
            .iter()
            .filter(|texture| texture.semantic == TS_COLOR_MAP && texture.name_hash == 0xa0ab_1041);
        if let (Some(base), None) = (primary.next(), primary.next()) {
            return Ok(base);
        }
        return Err("MaterialColorMapAmbiguous");
    }
    Ok(binding)
}

/// Persist primary light definitions and source color maps for the animated draw packets.
/// Map preparation has already resolved family/material remaps at this point.
pub fn export_film_materials(prepared: &assets::PreparedMatch, dir: &Path) -> std::io::Result<()> {
    let names: std::collections::HashSet<String> =
        serde_json::from_slice(&fs::read(dir.join("wanted.json"))?)?;
    if let Some(draw) = &prepared.world.draw {
        let lights: Vec<_> = draw
            .primary_lights
            .iter()
            .map(|light| {
                json!({
                    "name": light.def_name,
                    "type": light.light_type,
                    "color": light.color,
                    "direction": light.direction,
                    "origin": light.origin,
                    "radius": light.radius,
                    "cos_outer": light.cos_outer,
                    "cos_inner": light.cos_inner,
                })
            })
            .collect();
        fs::write(dir.join("lights.json"), serde_json::to_vec(&lights)?)?;
    }
    let catalog = &prepared.materials.population;
    for material in &catalog.materials {
        let tag = format!(
            "{}-{}",
            material.namespace.as_str(),
            material.name.as_str().replace('/', "_")
        );
        if !names.contains(&tag) {
            continue;
        }
        let binding = |semantic| {
            material
                .textures
                .iter()
                .find(|texture| texture.semantic == semantic)
        };
        let maps = [
            (tag.clone(), single_color_binding(material).ok(), false),
            (
                format!("{tag}.normal"),
                binding(asset_material::TS_NORMAL_MAP),
                true,
            ),
            (
                format!("{tag}.specular"),
                binding(asset_material::TS_SPECULAR_MAP),
                false,
            ),
        ];
        for (file_name, texture, is_normal) in maps {
            let Some(image) = texture
                .and_then(|binding| binding.image)
                .and_then(|index| catalog.images.get(index))
                .and_then(|image| image.decoded.as_ref())
            else {
                continue;
            };
            let Ok((width, height, mut rgba)) = decoded_image_top_level_rgba8(image) else {
                continue;
            };
            if is_normal {
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    let [x, y] = decode_dxt5nm_xy([
                        0.0,
                        f32::from(pixel[1]) / 255.0,
                        0.0,
                        f32::from(pixel[3]) / 255.0,
                    ]);
                    // The Blender mesh importer flips the vertical UV coordinate.
                    let inv_len = (x * x + y * y + 1.0).sqrt().recip();
                    for (dst, axis) in pixel.iter_mut().zip([x, -y, 1.0]) {
                        *dst = ((axis * inv_len * 0.5 + 0.5) * 255.0).round() as u8;
                    }
                    pixel[3] = 255;
                }
            }
            use std::io::Write;
            let mut file = BufWriter::new(fs::File::create(dir.join(file_name))?);
            file.write_all(&width.to_le_bytes())?;
            file.write_all(&height.to_le_bytes())?;
            file.write_all(&rgba)?;
            file.flush()?;
        }
    }
    Ok(())
}

fn sampler_json(state: u8) -> Result<Value, &'static str> {
    let linear = match state & 0b111 {
        1 => false,
        2..=4 => true,
        _ => return Err("MaterialSamplerUnsupported"),
    };
    let mip = (state >> 3) & 0b11;
    let mag = if linear { 9729 } else { 9728 };
    let min = match (linear, mip) {
        (false, 0) => 9728,
        (true, 0) => 9729,
        (false, 1) => 9984,
        (true, 1) => 9985,
        (false, 2) => 9986,
        (true, 2) => 9987,
        (_, _) => return Err("MaterialSamplerUnsupported"),
    };
    Ok(json!({
        "magFilter": mag,
        "minFilter": min,
        "wrapS": if state & (1 << 5) != 0 { 33071 } else { 10497 },
        "wrapT": if state & (1 << 6) != 0 { 33071 } else { 10497 },
        "extras": {"iw4l": {"sampler_state": state}},
    }))
}

fn placement_trs(placement: &StaticModelPlacement) -> Result<PlacementTrs, &'static str> {
    let columns = placement.axis.map(Vec3::from_array);
    if !placement.origin.iter().all(|value| value.is_finite())
        || !placement.scale.is_finite()
        || placement.scale == 0.0
        || columns.iter().any(|axis| !axis.is_finite())
    {
        return Err("PlacementTransformInvalid");
    }
    const TOLERANCE: f32 = 1.0e-3;
    if columns
        .iter()
        .any(|axis| (axis.length_squared() - 1.0).abs() > TOLERANCE)
        || columns[0].dot(columns[1]).abs() > TOLERANCE
        || columns[0].dot(columns[2]).abs() > TOLERANCE
        || columns[1].dot(columns[2]).abs() > TOLERANCE
    {
        return Err("PlacementTransformInvalid");
    }
    let source = Mat3::from_cols(columns[0], columns[1], columns[2]);
    if (source.determinant() - 1.0).abs() > TOLERANCE {
        return Err("PlacementTransformInvalid");
    }
    let conversion = basis_conversion();
    let converted = conversion * source * conversion.transpose();
    let rotation = Quat::from_mat3(&converted).normalize();
    if !rotation.is_finite() {
        return Err("PlacementTransformInvalid");
    }
    Ok((
        convert_position(placement.origin),
        rotation.to_array(),
        [placement.scale; 3],
    ))
}

fn basis_conversion() -> Mat3 {
    Mat3::from_cols(Vec3::X, -Vec3::Z, Vec3::Y)
}

fn convert_position([x, y, z]: [f32; 3]) -> [f32; 3] {
    [
        x * INCHES_TO_METERS,
        z * INCHES_TO_METERS,
        -y * INCHES_TO_METERS,
    ]
}

fn convert_direction([x, y, z]: [f32; 3]) -> Result<[f32; 3], &'static str> {
    let value = Vec3::new(x, z, -y);
    if !value.is_finite() || value.length_squared() <= f32::EPSILON {
        return Err("GeometryNonFinite");
    }
    Ok(value.normalize().to_array())
}

fn vec3_bounds(values: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for value in values {
        for component in 0..3 {
            min[component] = min[component].min(value[component]);
            max[component] = max[component].max(value[component]);
        }
    }
    (min, max)
}

fn require_count(got: usize, expected: usize) -> Result<(), &'static str> {
    if got == expected {
        Ok(())
    } else {
        Err("GeometryAttributeCountMismatch")
    }
}

fn safe_name(name: &str) -> String {
    let safe = name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    if safe.is_empty() {
        "unnamed".into()
    } else {
        safe
    }
}

fn write_png(path: &Path, image: &PendingImage) -> Result<(), String> {
    let file =
        fs::File::create(path).map_err(|error| format!("create {}: {error}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder
        .write_header()
        .map_err(|error| format!("PNG header {}: {error}", path.display()))?;
    writer
        .write_image_data(&image.pixels)
        .map_err(|error| format!("PNG pixels {}: {error}", path.display()))
}
