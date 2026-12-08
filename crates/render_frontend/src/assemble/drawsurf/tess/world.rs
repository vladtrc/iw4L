use std::sync::Arc;

use crate::assemble::drawsurf::{
    SurfaceLightmapId, SurfaceReflectionProbeId, SurfaceSamplerInputs,
};
use crate::prepare::scene::world::WorldScene;

pub use render_gpu::contracts::WorldVertex;

pub use render_gpu::contracts::WorldVertexRefusal;

#[derive(Clone, Debug, Default)]
pub struct WorldDrawGpuPlan {
    pub packed_vertices: asset_world::WorldVertexPayload,

    pub surface_sampler_inputs: Vec<SurfaceSamplerInputs>,

    pub upload_pending: bool,
    pub vertex_share:
        Option<asset_transport::cooked_bundle::CookedRows<[u8; asset_iw4::size::GFX_WORLD_VERTEX]>>,
    pub index_share: Option<asset_transport::cooked_bundle::CookedRows<u32>>,
    pub range_share: Option<Arc<Vec<(u32, u32)>>>,
    pub layer_share: Option<Arc<Vec<u8>>>,
    pub world_vertex_count: u32,
    pub draw_rows: asset_transport::cooked_bundle::CookedRows<asset_world::StaticDrawRow>,
}

impl WorldDrawGpuPlan {
    pub fn exact_packed_vertices(
        &self,
    ) -> Result<&[[u8; asset_iw4::size::GFX_WORLD_VERTEX]], WorldVertexRefusal> {
        let table_stride =
            asset_iw4::vertex_decl::stream_extent(asset_iw4::vertex_decl::WORLD_VERTEX_TYPE, 0);
        if table_stride != Some(asset_iw4::size::GFX_WORLD_VERTEX as u16) {
            return Err(WorldVertexRefusal::StrideMismatch { table_stride });
        }
        let vertices = if let Some(share) = self.vertex_share.as_ref() {
            share.as_slice()
        } else {
            match self.packed_vertices.type2_stream0() {
                Ok(vertices) => vertices,
                Err(source_layout) => {
                    return Err(WorldVertexRefusal::ForeignLayout { source_layout });
                }
            }
        };
        if vertices.len() != self.world_vertex_count as usize {
            return Err(WorldVertexRefusal::VertexCountMismatch {
                packed: vertices.len(),
                decoded: self.world_vertex_count as usize,
            });
        }
        Ok(vertices)
    }

    pub fn indices(&self) -> &[u32] {
        self.index_share
            .as_ref()
            .map_or(&[], |rows| rows.as_slice())
    }

    pub fn surface_ranges(&self) -> &[(u32, u32)] {
        super::published_rows(&self.range_share)
    }

    pub fn vertex_layer_rows(&self) -> &[u8] {
        super::published_rows(&self.layer_share)
    }

    pub fn publish_extract_shares(&mut self) {
        if self.vertex_share.is_none() {
            match std::mem::replace(
                &mut self.packed_vertices,
                asset_world::WorldVertexPayload::Unavailable {
                    source_layout: "packed payload published for extract",
                },
            ) {
                asset_world::WorldVertexPayload::Captured { rows, .. } => {
                    self.vertex_share = Some(rows);
                }
                unavailable => self.packed_vertices = unavailable,
            }
        }
    }

    pub fn from_scene(scene: &mut WorldScene) -> Self {
        let packed_vertices = std::mem::replace(
            &mut scene.retained_packed_vertices,
            asset_world::WorldVertexPayload::Unavailable {
                source_layout: "packed payload consumed by WorldDrawGpuPlan",
            },
        );
        let vertex_layer = std::mem::take(&mut scene.retained_vertex_layer);
        let n = scene.retained_positions.len();
        let draw_rows = std::mem::take(&mut scene.cooked_world_draw_rows);

        drop(std::mem::take(&mut scene.retained_tangents));
        drop(std::mem::take(&mut scene.retained_colors));
        drop(std::mem::take(&mut scene.retained_texture_uvs));

        let Some(cull) = scene.cull.as_ref() else {
            let upload_pending = n != 0;
            let mut plan = Self {
                packed_vertices,
                surface_sampler_inputs: Vec::new(),
                upload_pending,
                vertex_share: None,
                index_share: Some(Default::default()),
                range_share: Some(Arc::new(Vec::new())),
                layer_share: Some(Arc::new(vertex_layer)),
                world_vertex_count: n as u32,
                draw_rows,
            };
            plan.publish_extract_shares();
            return plan;
        };

        let indices = cull.packed_indices.clone();
        let surface_ranges = cull.surface_index_ranges.clone();

        let surface_sampler_inputs = cull
            .surface_batch_ranges
            .iter()
            .map(|&(batch, _, _)| {
                let Some(batch) = scene.batches.get(batch) else {
                    return SurfaceSamplerInputs::default();
                };
                SurfaceSamplerInputs {
                    reflection_probe: Some(SurfaceReflectionProbeId(batch.reflection_probe_index)),
                    primary_lightmap: batch
                        .lightmapped
                        .then_some(SurfaceLightmapId(batch.lightmap_index)),
                    secondary_lightmap: batch
                        .lightmapped
                        .then_some(SurfaceLightmapId(batch.lightmap_index)),
                }
            })
            .collect();

        let upload_pending = n != 0 && !indices.is_empty();
        let mut plan = Self {
            packed_vertices,
            surface_sampler_inputs,
            upload_pending,
            vertex_share: None,
            index_share: Some(indices),
            range_share: Some(surface_ranges),
            layer_share: Some(Arc::new(vertex_layer)),
            world_vertex_count: n as u32,
            draw_rows,
        };
        plan.publish_extract_shares();
        plan
    }
}

pub fn build_world_draw_gpu_plan(frontend: &mut crate::RenderFrontendState) {
    let job = &frontend.world_spawn_job;
    if job.phase != crate::prepare::scene::spawn::WorldSpawnPhase::WorldTess {
        return;
    }
    if frontend.world_draw_gpu_plan.is_some() {
        return;
    }
    let Some(scene) = frontend.world_scene.as_mut() else {
        return;
    };
    let plan = WorldDrawGpuPlan::from_scene(scene);
    for batch in &scene.batches {
        let runtime = batch
            .material
            .and_then(|material| scene.runtime_material_catalog.derived(material));
        if runtime.is_some_and(|m| m.unlit)
            && runtime.is_some_and(|m| m.uv_anim() != [0.0; 4] || m.falloff_begin()[3] >= 0.5)
        {
            diag::info!(
                World,
                "world unlit anim: {} uvAnim={:?} falloffParms={:?} falloffBegin={:?} falloffEnd={:?}",
                runtime.map(|m| m.name.as_str()).unwrap_or("<none>"),
                runtime.map(|m| m.uv_anim()),
                runtime.map(|m| m.falloff_parms()),
                runtime.map(|m| m.falloff_begin()),
                runtime.map(|m| m.falloff_end()),
            );
        }
    }
    let exact_vertex_status = match plan.exact_packed_vertices() {
        Ok(vertices) => format!("READY records={} stride=0x2c", vertices.len()),
        Err(refusal) => format!("REFUSED({refusal:?})"),
    };
    let probe_surfaces = plan
        .surface_sampler_inputs
        .iter()
        .filter(|inputs| inputs.reflection_probe.is_some())
        .count();
    let lightmap_surfaces = plan
        .surface_sampler_inputs
        .iter()
        .filter(|inputs| inputs.secondary_lightmap.is_some())
        .count();
    diag::info!(
        World,
        "world drawsurf tess plan: batches={} verts={} indices={} retail_vb={} surface_inputs={}/{} probe/lightmap (material execution deferred to Colour product); mark_clip_verts pos={} lmap={} nrm={}",
        scene.batches.len(),
        plan.world_vertex_count,
        plan.indices().len(),
        exact_vertex_status,
        probe_surfaces,
        lightmap_surfaces,
        scene.retained_positions.len(),
        scene.retained_lightmap_uvs.len(),
        scene.retained_normals.len(),
    );
    frontend.world_draw_gpu_plan = Some(plan);
}
