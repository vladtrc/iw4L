use crate::presentation_anim::geometry::install_retained_packed;
use crate::scene::{SmodelPassMaterial, WorldModelLightingAtlas};
use asset_material::runtime::{RuntimeMaterialCatalog, SortedMaterialOrdinal};

use crate::presentation_anim::anim::fpv_pose::PosedModelSurface;
use crate::presentation_anim::anim::remote_body::RemoteBodySkinnedItem;
use crate::presentation_anim::anim::xmodel_pose::PosedSmodelSurface;
use crate::presentation_anim::draw::{
    DynEntAssetDraw, DynEntDrawPlan, FPV_PACKED_EMPTY_PLAN, FPV_PACKED_UNAVAILABLE, FpvDrawPlan,
    ItemDrawPlan, MissileDrawPlan, PackedModelRows, RemoteBodyDrawPlan, RemoteBodySurfaceDraw,
    RigidModelDrawPlan, ScriptModelAssetDraw, ScriptModelDrawPlan, stamp_plan_geometry,
    topology_fingerprint,
};

pub const XMODEL_PACKED_UNAVAILABLE: &str =
    "xmodel merge GfxPackedVertex missing or count-mismatched; decoded float is not packed VB";
pub const XMODEL_PACKED_EMPTY_PLAN: &str = "xmodel plan has no vertices";

impl PackedModelRows {
    pub fn append_posed(
        &mut self,
        surfaces: &[PosedModelSurface],
        materials: &[Option<SmodelPassMaterial>],
    ) -> Vec<(u32, u32)> {
        let mut vertex_count = self.vertex_count();
        let mut packed_ok = vertex_count == 0
            || matches!(
                self.packed_vertices,
                asset_world::PackedVertexPayload::Iw4(_)
            );
        let mut packed = match std::mem::take(&mut self.packed_vertices) {
            asset_world::PackedVertexPayload::Iw4(rows) => rows,
            asset_world::PackedVertexPayload::Unavailable { .. } => Vec::new(),
        };
        let mut rows = Vec::new();
        for (surface, material) in surfaces.iter().zip(materials) {
            let Some(material) = material else { continue };
            if surface.vert_n == 0
                || surface.indices.is_empty()
                || surface
                    .indices
                    .iter()
                    .any(|&i| i as usize >= surface.vert_n)
            {
                continue;
            }
            let base = vertex_count as u32;
            let range = (self.indices.len() as u32, surface.indices.len() as u32);
            self.indices
                .extend(surface.indices.iter().map(|&i| base + i));
            vertex_count += surface.vert_n;
            if packed_ok && surface.packed_vertices.len() == surface.vert_n {
                packed.extend_from_slice(&surface.packed_vertices);
            } else {
                packed_ok = false;
                packed.clear();
            }
            rows.push((
                self.surface_ranges.len() as u32,
                self.materials.len() as u32,
            ));
            self.surface_ranges.push(range);
            self.materials.push(material.clone());
        }
        self.unavailable_vertex_count = if packed_ok { 0 } else { vertex_count };
        self.packed_vertices = install_retained_packed(
            packed_ok,
            packed,
            vertex_count,
            XMODEL_PACKED_EMPTY_PLAN,
            XMODEL_PACKED_UNAVAILABLE,
        );
        rows
    }
}

pub fn body_lit_pass_material(
    lighting: &WorldModelLightingAtlas,
    catalog: &RuntimeMaterialCatalog,
    material_key: &asset_core::MaterialKey,
) -> Option<SmodelPassMaterial> {
    let ordinal = catalog
        .material_for_key(material_key)
        .and_then(|m| {
            catalog
                .parts()
                .sorted_materials
                .ordinal_for_asset_id(usize::from(m.asset_id.0))
        })
        .map(SortedMaterialOrdinal::get)?;
    lit_xmodel_pass_material(lighting, ordinal)
}

pub fn bound_lit_xmodel_pass_material(
    lighting: &WorldModelLightingAtlas,
    catalog: &RuntimeMaterialCatalog,
    material_index: assets::MaterialIndex,
) -> Option<SmodelPassMaterial> {
    lit_xmodel_pass_material(
        lighting,
        catalog.ordinal_for_asset_id(material_index)?.get(),
    )
}

pub fn authored_lit_xmodel_pass_material(
    lighting: &WorldModelLightingAtlas,
    catalog: &RuntimeMaterialCatalog,
    image_handles: &[Option<crate::scene::TextureHandle>],
    authored: assets::MaterialIndex,
) -> Option<SmodelPassMaterial> {
    let world_material = catalog.derived(authored)?;
    let ordinal = catalog.ordinal_for_asset_id(authored)?;
    let maps = crate::scene::runtime_maps(Some(authored), catalog, image_handles);
    let mut pass = lit_xmodel_pass_material(lighting, ordinal.get())?;
    pass.color = maps.color;
    pass.specular = maps.specular;
    pass.draw_mode = maps.draw_mode;
    pass.cull_mode = maps.cull_mode;
    pass.env_map_parms = maps.env_map_parms;
    pass.sort_key = world_material.sort_key;
    Some(pass)
}

fn lit_xmodel_pass_material(
    lighting: &WorldModelLightingAtlas,
    material_sorted_index: u32,
) -> Option<SmodelPassMaterial> {
    use lighting_iw4::{
        MODEL_LIGHTING_INV_ATLAS_WIDTH, MODEL_LIGHTING_VOLUME_W, model_lighting_inv_image_height,
        model_lighting_lookup_scale,
    };
    let inv_h = model_lighting_inv_image_height(lighting.dims.image_height)?;
    let scale = model_lighting_lookup_scale(inv_h);
    Some(SmodelPassMaterial {
        model_lighting_required: true,
        color: None,
        specular: None,
        probe: None,
        atlas: Some(lighting.image.clone()),
        draw_mode: None,
        cull_mode: None,
        env_map_parms: [0.0; 4],
        lighting_lookup_scale: [scale.u, scale.v, scale.w, scale.q],
        atlas_lookup: [
            MODEL_LIGHTING_INV_ATLAS_WIDTH as f32,
            inv_h,
            MODEL_LIGHTING_VOLUME_W,
            0.0,
        ],
        sort_key: 0,
        material_sorted_index: Some(material_sorted_index),
    })
}

/// Append only topology. The skin compute jobs own every referenced output
/// vertex; there is no CPU placeholder vertex stream for this producer.
pub fn append_remote_body_topology(
    plan: &mut RemoteBodyDrawPlan,
    indices: &[u32],
    decoded_n: usize,
) -> Option<(u32, u32)> {
    if decoded_n == 0 || indices.is_empty() {
        return None;
    }
    let (vert_base, index_base) = (plan.decoded_n as u32, plan.indices.len() as u32);
    plan.decoded_n = plan.decoded_n.saturating_add(decoded_n);
    plan.indices
        .extend(indices.iter().map(|&index| vert_base + index));
    Some((vert_base, index_base))
}

pub fn push_remote_body_cpu_draw(
    plan: &mut RemoteBodyDrawPlan,
    (index_start, index_count): (u32, u32),
    item: &RemoteBodySkinnedItem,
    lighting_handle: u32,
    scene_light_index: u8,
    reflection_probe_index: u8,
    material: u32,
) {
    if lighting_handle == 0 || index_count == 0 {
        return;
    }
    let range_idx = plan.surface_ranges.len() as u32;
    plan.surface_ranges.push((index_start, index_count));
    plan.draws.push(RemoteBodySurfaceDraw {
        surface: range_idx,
        material,
        world_from_local: item.world_from_local,
        lighting_handle,
        scene_light_index,
        reflection_probe_index,
        scene_entnum: Some(item.client),
    });
}

pub fn finish_remote_body_draw_plan(plan: &mut RemoteBodyDrawPlan) {
    plan.revisions.topology =
        topology_fingerprint(&plan.indices, &plan.surface_ranges, plan.decoded_n);
}

pub fn append_script_model_asset(
    plan: &mut ScriptModelDrawPlan,
    key: asset_world::MapXModelAssetKey,
    dobj_state: xmodel_runtime::DObjSemanticState,
    camera_lods: Vec<Option<u8>>,
    surfaces: &[PosedSmodelSurface],
    materials: &[Option<SmodelPassMaterial>],
) -> usize {
    let mut packed = match std::mem::take(&mut plan.rows.packed_vertices) {
        asset_world::PackedVertexPayload::Iw4(rows) => rows,
        asset_world::PackedVertexPayload::Unavailable { .. } => Vec::new(),
    };
    let (mut rows, mut gpu_surfaces) = (Vec::new(), Vec::new());
    for (source_surface, (surface, material)) in surfaces.iter().zip(materials).enumerate() {
        let Some(material) = material else { continue };
        if surface.vert_n == 0
            || surface.indices.is_empty()
            || surface
                .indices
                .iter()
                .any(|&i| i as usize >= surface.vert_n)
        {
            continue;
        }
        assert_eq!(
            surface.packed_vertices.len(),
            surface.vert_n,
            "script packed vertex count"
        );
        let (first_vertex, first_index) = (packed.len() as u32, plan.rows.indices.len() as u32);
        packed.extend_from_slice(&surface.packed_vertices);
        plan.rows
            .indices
            .extend(surface.indices.iter().map(|i| first_vertex + i));
        gpu_surfaces.push(crate::presentation_anim::draw::ScriptGpuPlacement {
            source_surface,
            first_vertex,
            vertex_count: surface.vert_n as u32,
        });
        rows.push((
            plan.rows.surface_ranges.len() as u32,
            plan.rows.materials.len() as u32,
        ));
        plan.rows
            .surface_ranges
            .push((first_index, surface.indices.len() as u32));
        plan.rows.materials.push(material.clone());
    }
    let packed_n = packed.len();
    plan.rows.packed_vertices = install_retained_packed(
        true,
        packed,
        packed_n,
        XMODEL_PACKED_EMPTY_PLAN,
        XMODEL_PACKED_UNAVAILABLE,
    );
    plan.assets.push(ScriptModelAssetDraw {
        gpu_geometry_id: 0,
        gpu_surfaces,
        key,
        dobj_state,
        camera_lods,
        surfaces: rows,
    });
    plan.revisions.bump_surfaces();
    plan.geometry_dirty = true;
    plan.assets.len() - 1
}

pub fn retain_script_model_assets(plan: &mut ScriptModelDrawPlan, keep: &[bool]) {
    debug_assert_eq!(keep.len(), plan.assets.len());
    if keep.iter().all(|k| *k) {
        return;
    }
    let packed_src = match &plan.rows.packed_vertices {
        asset_world::PackedVertexPayload::Iw4(rows) => Some(rows.as_slice()),
        asset_world::PackedVertexPayload::Unavailable { .. } => None,
    };
    let mut next = ScriptModelDrawPlan::default();
    next.rows.indices.reserve(plan.rows.indices.len());
    next.rows
        .surface_ranges
        .reserve(plan.rows.surface_ranges.len());
    next.rows.materials.reserve(plan.rows.materials.len());
    next.assets.reserve(plan.assets.len());
    let mut packed_dst = Vec::with_capacity(packed_src.map_or(0, <[_]>::len));
    let mut packed_ok = packed_src.is_some();
    for (asset_index, asset) in plan.assets.iter().enumerate() {
        if !keep.get(asset_index).copied().unwrap_or(false) {
            continue;
        }
        let (mut new_surfaces, mut gpu_surfaces) = (Vec::new(), Vec::new());
        for (placement_index, &(surf_i, mat_i)) in asset.surfaces.iter().enumerate() {
            let Some(&(index_start, count)) = plan.rows.surface_ranges.get(surf_i as usize) else {
                continue;
            };
            let start = index_start as usize;
            let Some(slice) = plan
                .rows
                .indices
                .get(start..start.saturating_add(count as usize))
            else {
                continue;
            };
            let placement = &asset.gpu_surfaces[placement_index];
            let (vmin, vertex_count, vbase) = (
                placement.first_vertex,
                placement.vertex_count,
                packed_dst.len() as u32,
            );
            if packed_ok && let Some(src) = packed_src {
                if let Some(rows) = src.get(vmin as usize..vmin as usize + vertex_count as usize) {
                    packed_dst.extend_from_slice(rows);
                } else {
                    packed_ok = false;
                    packed_dst.clear();
                }
            }
            let index_start_new = next.rows.indices.len() as u32;
            next.rows
                .indices
                .extend(slice.iter().map(|i| vbase + (*i - vmin)));
            let surface_index = next.rows.surface_ranges.len() as u32;
            next.rows.surface_ranges.push((index_start_new, count));
            let Some(material) = plan.rows.materials.get(mat_i as usize) else {
                continue;
            };
            let material_index = next.rows.materials.len() as u32;
            next.rows.materials.push(material.clone());
            new_surfaces.push((surface_index, material_index));
            gpu_surfaces.push(crate::presentation_anim::draw::ScriptGpuPlacement {
                source_surface: asset
                    .gpu_surfaces
                    .get(placement_index)
                    .map_or(placement_index, |p| p.source_surface),
                first_vertex: vbase,
                vertex_count,
            });
        }
        next.assets.push(ScriptModelAssetDraw {
            gpu_geometry_id: asset.gpu_geometry_id,
            gpu_surfaces,
            key: asset.key.clone(),
            dobj_state: asset.dobj_state.clone(),
            camera_lods: asset.camera_lods.clone(),
            surfaces: new_surfaces,
        });
    }
    let packed_n = packed_dst.len();
    next.rows.packed_vertices = install_retained_packed(
        packed_ok,
        packed_dst,
        packed_n,
        XMODEL_PACKED_EMPTY_PLAN,
        XMODEL_PACKED_UNAVAILABLE,
    );
    next.revisions = plan.revisions;
    next.revisions.bump_surfaces();
    next.generation = plan.generation.wrapping_add(1);
    next.revision = plan.revision;
    next.revisions.bump_admission();
    next.geometry_dirty = true;
    *plan = next;
}

pub fn finish_script_model_draw_plan(plan: &mut ScriptModelDrawPlan) {
    if !std::mem::take(&mut plan.geometry_dirty) {
        return;
    }
    let _scope = perf::span!("script_model_geometry_publish", "iw4l.render");
    let topology = plan.rows.topology();
    if plan.revisions.topology != topology {
        plan.revisions.topology = topology;
        plan.revisions.bump_draws();
    }
    plan.revision = plan.revision.wrapping_add(1);
    perf::instant!("script_model_geometry_publication", "iw4l.render", |ctx| {
        ctx.arg("assets", plan.assets.len() as u64);
        ctx.arg("vertices", plan.vertex_count() as u64);
        ctx.arg("indices", plan.rows.indices.len() as u64);
    });
}

impl<A> RigidModelDrawPlan<A> {
    pub fn append_surfaces(
        &mut self,
        surfaces: &[PosedModelSurface],
        materials: &[Option<SmodelPassMaterial>],
    ) -> Vec<(u32, u32)> {
        let out = self.rows.append_posed(surfaces, materials);
        self.revisions.bump_surfaces();
        out
    }
}

pub fn append_missile_surfaces(
    plan: &mut MissileDrawPlan,
    surfaces: &[PosedModelSurface],
    materials: &[Option<SmodelPassMaterial>],
) -> Vec<(u32, u32)> {
    plan.append_surfaces(surfaces, materials)
}

pub fn append_item_surfaces(
    plan: &mut ItemDrawPlan,
    surfaces: &[PosedModelSurface],
    materials: &[Option<SmodelPassMaterial>],
) -> Vec<(u32, u32)> {
    plan.append_surfaces(surfaces, materials)
}

pub fn append_dynent_surfaces(
    plan: &mut DynEntDrawPlan,
    surfaces: &[PosedModelSurface],
    materials: &[Option<SmodelPassMaterial>],
) -> Vec<(u32, u32)> {
    plan.append_surfaces(surfaces, materials)
}

pub fn append_dynent_asset(
    plan: &mut DynEntDrawPlan,
    key: asset_world::MapXModelAssetKey,
    camera_lod: Option<u8>,
    surfaces: &[PosedModelSurface],
    materials: &[Option<SmodelPassMaterial>],
) {
    let asset_surfaces = plan.append_surfaces(surfaces, materials);
    plan.assets.push(DynEntAssetDraw {
        key,
        camera_lod,
        surfaces: asset_surfaces,
    });
}

fn stamp_fpv_geometry(plan: &mut FpvDrawPlan) {
    plan.revisions.bump_surfaces();
    let topology = topology_fingerprint(&plan.indices, &plan.surface_ranges, plan.decoded_n);
    plan.revision = stamp_plan_geometry(&mut plan.revisions, plan.revision, topology);
}

pub fn install_prepared_fpv_plan(
    plan: &mut FpvDrawPlan,
    geometry: &crate::presentation_anim::anim::fpv_rig::PreparedFpvGeometry,
    camo: Option<&std::collections::HashMap<usize, SmodelPassMaterial>>,
    lighting_handle: u32,
) {
    geometry.write_indices(&mut plan.indices);
    plan.surface_ranges.clear();
    plan.surface_ranges
        .extend_from_slice(&geometry.surface_ranges);
    plan.materials.clear();
    plan.materials.extend(
        geometry
            .materials
            .iter()
            .zip(&geometry.material_authored)
            .map(|(material, authored)| {
                camo.and_then(|swaps| swaps.get(authored))
                    .unwrap_or(material)
                    .clone()
            }),
    );
    plan.draws.clear();
    plan.draws.extend_from_slice(&geometry.draws);
    plan.decoded_n = geometry.dest_n;
    plan.lighting_handle = lighting_handle;
    plan.geometry_ok = false;
    plan.packed_vertices = install_retained_packed(
        geometry.packed_ok,
        vec![[0u8; asset_iw4::size::GFX_PACKED_VERTEX]; geometry.dest_n],
        geometry.dest_n,
        FPV_PACKED_EMPTY_PLAN,
        FPV_PACKED_UNAVAILABLE,
    );
    plan.hands_plan_n = Some(geometry.hands_plan_n);
    plan.gun_plan_n = Some(geometry.gun_plan_n);
    plan.scope_plan_n = Some(geometry.scope_plan_n);
    plan.scope_house_plan_n = Some(geometry.scope_house_plan_n);
    plan.scope_lens_plan_n = Some(geometry.scope_lens_plan_n);
    plan.plan_draw_n = Some(geometry.plan_draw_n);
    plan.plan_skip_n = Some(geometry.plan_skip_n);
    stamp_fpv_geometry(plan);
}

pub fn clear_fpv_draw_plan(plan: &mut FpvDrawPlan, lighting_handle: u32) {
    plan.skin_jobs.clear();
    let was_empty = plan.draws.is_empty() && plan.decoded_n == 0;
    plan.lighting_handle = lighting_handle;
    plan.geometry_ok = false;
    plan.settle_visible();
    plan.rig_generation = 0;
    if was_empty {
        return;
    }
    plan.indices.clear();
    plan.surface_ranges.clear();
    plan.materials.clear();
    plan.draws.clear();
    plan.decoded_n = 0;
    plan.packed_vertices = asset_world::PackedVertexPayload::Unavailable {
        source_layout: FPV_PACKED_EMPTY_PLAN,
    };
    plan.hands_plan_n = None;
    plan.gun_plan_n = None;
    plan.scope_plan_n = Some(0);
    plan.scope_house_plan_n = Some(0);
    plan.scope_lens_plan_n = Some(0);
    plan.plan_draw_n = Some(0);
    plan.plan_skip_n = Some(0);
    stamp_fpv_geometry(plan);
}

#[cfg(test)]
mod packed_rows_tests {
    use super::*;

    fn surface(value: u8) -> PosedModelSurface {
        PosedModelSurface {
            surface_index: 0,
            vert_n: 3,
            indices: vec![0, 1, 2],
            material: None,
            packed_vertices: vec![[value; asset_iw4::size::GFX_PACKED_VERTEX]; 3],
            model: 0,
        }
    }

    fn material() -> Option<SmodelPassMaterial> {
        Some(SmodelPassMaterial {
            model_lighting_required: false,
            color: None,
            specular: None,
            probe: None,
            atlas: None,
            draw_mode: None,
            cull_mode: None,
            env_map_parms: [0.0; 4],
            lighting_lookup_scale: [0.0; 4],
            atlas_lookup: [0.0; 4],
            sort_key: 0,
            material_sorted_index: None,
        })
    }

    #[test]
    fn packed_append_offsets_and_refuses_mismatches() {
        let mut rows = PackedModelRows::default();
        let mut invalid = surface(9);
        invalid.indices.push(3);
        assert_eq!(
            rows.append_posed(
                &[surface(1), invalid, surface(2)],
                &[material(), material(), material()]
            ),
            [(0, 0), (1, 1)]
        );
        assert_eq!(rows.vertex_count(), 6);
        assert_eq!(rows.indices(), &[0, 1, 2, 3, 4, 5]);
        assert_eq!(rows.surface_ranges(), &[(0, 3), (3, 3)]);
        assert!(
            matches!(rows.packed_vertices(), asset_world::PackedVertexPayload::Iw4(packed) if packed[0][0] == 1 && packed[3][0] == 2)
        );

        let mut missing = surface(3);
        missing.packed_vertices.pop();
        rows.append_posed(&[missing], &[material()]);
        rows.append_posed(&[surface(4)], &[material()]);
        assert_eq!(rows.vertex_count(), 12);
        assert_eq!(&rows.indices()[9..], &[9, 10, 11]);
        assert!(matches!(
            rows.packed_vertices(),
            asset_world::PackedVertexPayload::Unavailable {
                source_layout: XMODEL_PACKED_UNAVAILABLE
            }
        ));
        rows.clear();
        assert_eq!(rows.vertex_count(), 0);
        assert!(rows.indices().is_empty());
        rows.append_posed(&[surface(5)], &[material()]);
        assert!(
            matches!(rows.packed_vertices(), asset_world::PackedVertexPayload::Iw4(packed) if packed.len() == 3)
        );
    }

    #[test]
    fn rebuild_publishes_changed_packed_bytes_but_not_identical_rows() {
        let mut plan = MissileDrawPlan::default();
        let mut staged = MissileDrawPlan::default();
        let mut draws = Vec::new();
        let mut owners = Vec::new();
        staged.append_surfaces(&[surface(1)], &[material()]);
        plan.publish_rebuild(&mut staged, &mut draws, &mut owners);
        let revision = plan.revision;
        let topology = plan.revisions.topology;
        staged.clear_rebuild();
        staged.append_surfaces(&[surface(1)], &[material()]);
        plan.publish_rebuild(&mut staged, &mut draws, &mut owners);
        assert_eq!(plan.revision, revision);
        staged.clear_rebuild();
        staged.append_surfaces(&[surface(2)], &[material()]);
        plan.publish_rebuild(&mut staged, &mut draws, &mut owners);
        assert_ne!(plan.revision, revision);
        assert_eq!(plan.revisions.topology, topology);
        assert!(
            matches!(plan.packed_vertices(), asset_world::PackedVertexPayload::Iw4(packed) if packed[0][0] == 2)
        );
    }
}
