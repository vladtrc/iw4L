use std::sync::Arc;
use std::time::Instant;

use frame::FrameState;
use render_frontend::RenderFrontendState;
use render_frontend::assemble::drawsurf::tess::smodel::SmodelGpuPlan;
use render_frontend::assemble::drawsurf::tess::world::WorldDrawGpuPlan;
use render_frontend::presentation_fx::RenderFxState;
use render_frontend::scene::RenderSceneState;
use render_gpu::{
    ExtractedRenderFrameProducts, ExtractedRuntimeImageHandles, InstalledRenderWorld,
    PublishedRenderFrame, SamplerTable,
};

use crate::RenderState;

fn take_published<T>(share: Option<&Arc<Vec<T>>>) -> Arc<Vec<T>> {
    share.cloned().unwrap_or_default()
}

fn world_colour_extract_counts(plan: Option<&WorldDrawGpuPlan>) -> (usize, usize, usize) {
    match plan {
        Some(plan) => match plan.exact_packed_vertices() {
            Ok(vertices) => (
                vertices.len(),
                plan.indices().len(),
                plan.vertex_layer_rows().len(),
            ),
            Err(_) => (0, 0, 0),
        },
        None => (0, 0, 0),
    }
}

fn smodel_colour_extract_counts(plan: Option<&SmodelGpuPlan>) -> (usize, usize) {
    match plan {
        Some(plan) => match plan.exact_packed_vertices() {
            Ok(vertices) => (vertices.len(), plan.indices().len()),
            Err(_) => (0, 0),
        },
        None => (0, 0),
    }
}

pub fn extract_exact_colour(
    render_state: &RenderState,
    render: &mut render_gpu::NativeRenderShared,
) {
    let sealed = &render_state.published_render_frame;
    render.installed_world = sealed.world().clone();
    render.frame = sealed.clone();
}

#[derive(Default)]
pub struct RenderProductRuntime {
    enabled: bool,
    live: bool,
}

impl RenderProductRuntime {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    pub fn update(
        &mut self,
        frame: &FrameState,
        scene: &RenderSceneState,
        frontend: &RenderFrontendState,
        fx: &RenderFxState,
        render: &mut RenderState,
        boundaries: frame::render_runtime::ScopeBoundaries,
    ) {
        if !self.enabled {
            return;
        }
        let live = frame.in_match();
        if boundaries.live_scope || self.live != live {
            render.published_render_frame = PublishedRenderFrame::default();
        }
        if live {
            seal_render_frame(
                frame,
                scene,
                frontend,
                fx,
                render.sampler_table.as_ref(),
                &mut render.published_render_frame,
            );
        }
        self.live = live;
    }
}

fn seal_render_frame(
    frame: &FrameState,
    scene: &RenderSceneState,
    frontend: &RenderFrontendState,
    fx_state: &RenderFxState,
    samplers: Option<&SamplerTable>,
    existing_frame: &mut PublishedRenderFrame,
) {
    let runtime = &frontend.material_generation;
    let mat_frame = &frontend.material_frame_inputs;
    let assembly = &frontend.frame_assembly_inputs;
    let products = &frontend.render_frame_products;
    let skin_failure = &scene.skin_failure;
    let world = frontend.world_draw_gpu_plan.as_ref();
    let smodel = frontend.smodel_gpu_plan.as_ref();
    let world_products = frame.world_products.unwrap_or(frame::WorldProducts(None));
    let xmodel = &frontend.xmodel_draw_plan;
    let fx = &fx_state.code_mesh_plan;
    let particle_cloud = &fx_state.particle_cloud_plan;
    let mark_mesh = &fx_state.mark_mesh_plan;
    let glass_mesh = &frontend.glass_mesh_plan;
    let images = frontend.runtime_image_handles.as_ref();
    let spawn_job = &frontend.gpu_submit_demand;
    let sun_def = frontend.map_sun_effects.def;
    let sun_frame = frontend.sun_effects_frame_input.frame;
    let generation = runtime.catalog.generation_id();
    let snapshot = products.published();
    let coherent = frame_submission_matches(Some(assembly), &snapshot, generation);
    if !coherent {
        *existing_frame = PublishedRenderFrame::default();
        return;
    }
    let existing_world = existing_frame.world();
    let frame_products = ExtractedRenderFrameProducts(snapshot);
    let cpu_port_len = runtime.programs.ports().len();
    let skip_ports = {
        let world = existing_world;
        render_gpu::colour_ports_static(
            world.generation,
            world.ports.len(),
            generation,
            cpu_port_len,
        )
    };
    let (ports, _ports_ms) = if skip_ports {
        (Vec::new(), 0.0_f32)
    } else {
        let ports_started = Instant::now();

        let ports: Vec<render_gpu::AdmittedExactPort> = runtime
            .programs
            .ports()
            .iter()
            .map(|port| render_gpu::AdmittedExactPort {
                id: port.id(),
                abi: port.shared_abi(),
                module: port.shared_module(),
                layout: port.shared_layout(),
                clipped: port.clipped_modules(),
                uber_class: port.uber_class(),
            })
            .collect();
        (ports, ports_started.elapsed().as_secs_f32() * 1000.0)
    };
    let warm_pipelines = spawn_job.warm_pipelines;
    let (world_v, world_i, world_layer_n) = world_colour_extract_counts(world.as_deref());
    let (smodel_v, smodel_i) = smodel_colour_extract_counts(smodel.as_deref());

    let skip_world_smodel = {
        let world = existing_world;
        world.generation == generation
            && world
                .static_geometry_identity()
                .matches(render_gpu::StaticGeometryIdentity {
                    world_products,
                    world_vertex_count: world_v,
                    world_index_count: world_i,
                    world_layer_count: world_layer_n,
                    smodel_vertex_count: smodel_v,
                    smodel_index_count: smodel_i,
                })
    };
    let static_geometry = if skip_world_smodel {
        existing_world.static_geometry.clone()
    } else {
        let empty_static = || {
            (
                Default::default(),
                Arc::new(Vec::new()),
                Default::default(),
                Arc::new(Vec::new()),
                None,
            )
        };
        let (
            world_vertices,
            world_layer,
            world_indices,
            world_surface_ranges,
            world_vertex_refusal,
        ) = match world.as_ref() {
            Some(plan) => match plan.exact_packed_vertices() {
                Ok(_) => {
                    let verts = plan.vertex_share.clone().unwrap_or_default();
                    let layer = take_published(plan.layer_share.as_ref());
                    let inds = plan.index_share.clone().unwrap_or_default();
                    let ranges = take_published(plan.range_share.as_ref());
                    (verts, layer, inds, ranges, None)
                }
                Err(cause) => {
                    let (empty_v, empty_l, empty_i, empty_r, _) = empty_static();
                    (empty_v, empty_l, empty_i, empty_r, Some(cause))
                }
            },
            None => empty_static(),
        };
        let empty_smodel = || {
            (
                Arc::new(Vec::new()),
                Arc::new(Vec::new()),
                Arc::new(Vec::new()),
                None,
                Arc::new(Vec::new()),
            )
        };
        let (
            smodel_vertices,
            smodel_indices,
            smodel_surface_ranges,
            smodel_vertex_refusal,
            smodel_surface_verts,
        ) = match smodel.as_ref() {
            Some(plan) => match plan.exact_packed_vertices() {
                Ok(_) => {
                    let verts = take_published(plan.packed_share.as_ref());
                    let inds = take_published(plan.index_share.as_ref());
                    let ranges = take_published(plan.range_share.as_ref());
                    let vert_ranges = take_published(plan.vert_range_share.as_ref());
                    (verts, inds, ranges, None, vert_ranges)
                }
                Err(cause) => {
                    let (empty_v, empty_i, empty_r, _, empty_vr) = empty_smodel();
                    (empty_v, empty_i, empty_r, Some(cause), empty_vr)
                }
            },
            None => empty_smodel(),
        };
        let smodel_vertex_lighting = match smodel.as_ref() {
            Some(plan) if smodel_vertex_refusal.is_none() => {
                take_published(plan.vertex_lighting_share.as_ref())
            }
            _ => Arc::new(Vec::new()),
        };
        let material_ids = |material: Option<asset_core::MaterialIndex>| {
            material
                .and_then(|id| runtime.gpu_materials.materials.get(id.order()))
                .map_or([render_gpu::NO_MATERIAL; 2], |row| {
                    [row.material_id, row.technique_set_id]
                })
        };
        let world_ids: Vec<_> = frontend
            .world_scene
            .as_ref()
            .or(frontend.staged_world_scene.as_ref())
            .and_then(|scene| scene.cull.as_ref())
            .map(|cull| {
                cull.surface_materials
                    .iter()
                    .copied()
                    .map(material_ids)
                    .collect()
            })
            .unwrap_or_default();
        let mut smodel_ids = vec![[render_gpu::NO_MATERIAL; 2]; smodel_surface_ranges.len()];
        if let Some(plan) = smodel.as_ref() {
            for &(surface, material) in plan
                .meshes
                .iter()
                .flat_map(|mesh| mesh.surfaces_by_lod.iter())
                .flatten()
            {
                if let Some(slot) = smodel_ids.get_mut(surface as usize) {
                    *slot = material_ids(material);
                }
            }
        }
        let world_draw_rows = render_gpu::static_draw_rows(
            &world_vertices,
            &world_indices,
            &world_surface_ranges,
            &world_ids,
        );
        let smodel_draw_rows = render_gpu::static_draw_rows(
            &smodel_vertices,
            &smodel_indices,
            &smodel_surface_ranges,
            &smodel_ids,
        );
        let world_authored_bounds = frontend.world_scene.as_ref()
            .or(frontend.staged_world_scene.as_ref())
            .and_then(|scene| scene.cull.as_ref())
            .map(|cull| cull.dpvs.surface_bounds.clone())
            .unwrap_or_default();
        let smodel_authored_bounds = frontend.world_scene.as_ref()
            .or(frontend.staged_world_scene.as_ref())
            .and_then(|scene| scene.cull.as_ref())
            .filter(|cull| cull.atlas_layers.is_empty())
            .map(|cull| cull.dpvs.smodel_bounds.clone())
            .unwrap_or_default();
        Arc::new(render_gpu::ExtractedStaticGeometry {
            smodel_authored_bounds,
            world_authored_bounds,
            world_draw_rows,
            smodel_draw_rows,
            world_vertices,
            world_layer,
            world_indices,
            world_surface_ranges,
            world_vertex_refusal,
            smodel_vertices,
            smodel_indices,
            smodel_surface_ranges,
            smodel_vertex_refusal,
            smodel_surface_verts,
            smodel_vertex_lighting,
        })
    };
    let (xmodel_vertices, xmodel_indices, xmodel_surface_ranges, xmodel_vertex_refusal) =
        match xmodel.exact_packed_vertices() {
            Ok(vertices) => {
                let verts = Arc::clone(vertices);
                let inds = take_published(xmodel.index_share.as_ref());
                let ranges = take_published(xmodel.range_share.as_ref());
                (verts, inds, ranges, None)
            }
            Err(cause) => (
                Arc::default(),
                Arc::new(Vec::new()),
                Arc::new(Vec::new()),
                Some(cause),
            ),
        };
    let xmodel_revision = xmodel.revision;
    let xmodel_topology_revision = xmodel.topology_revision;
    let (fx_vertices, fx_indices, fx_surface_ranges, fx_vertex_refusal, fx_revision) =
        match fx.exact_packed_vertices() {
            Ok(_) => {
                let verts = Arc::clone(&fx.vertices);
                let inds = Arc::clone(&fx.indices);
                let ranges = take_published(fx.range_share.as_ref());
                (verts, inds, ranges, None, fx.revision)
            }
            Err(cause) => (
                Arc::new(Vec::new()),
                Arc::new(Vec::new()),
                Arc::new(Vec::new()),
                Some(cause),
                fx.revision,
            ),
        };
    let (
        particle_cloud_vertices,
        particle_cloud_indices,
        particle_cloud_surface_ranges,
        particle_cloud_template,
        particle_cloud_revision,
    ) = {
        let ranges = take_published(particle_cloud.range_share.as_ref());
        (
            Arc::clone(&particle_cloud.vertices),
            Arc::clone(&particle_cloud.indices),
            ranges,
            particle_cloud.template_counts(),
            particle_cloud.revision,
        )
    };
    let (mark_mesh_vertices, mark_mesh_indices, mark_mesh_surface_ranges, mark_mesh_revision) = {
        let verts = Arc::clone(&mark_mesh.vertices);
        let inds = Arc::clone(&mark_mesh.indices);
        let ranges = take_published(mark_mesh.range_share.as_ref());
        (verts, inds, ranges, mark_mesh.revision)
    };
    let (
        glass_mesh_vertices,
        glass_mesh_indices,
        glass_mesh_surface_ranges,
        glass_mesh_vertex_refusal,
        glass_mesh_revision,
    ) = match glass_mesh.exact_packed_vertices() {
        Ok(_) => {
            let verts = Arc::clone(&glass_mesh.vertices);
            let inds = Arc::clone(&glass_mesh.indices);
            let ranges = take_published(glass_mesh.range_share.as_ref());
            (verts, inds, ranges, None, glass_mesh.revision)
        }
        Err(cause) => (
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            Some(cause),
            glass_mesh.revision,
        ),
    };
    let image_handles = images.cloned().unwrap_or_default();

    let mut exec_frame = existing_frame.exec_frame.clone();
    render_frontend::assemble::drawsurf::material_exec::refresh(
        &mut exec_frame,
        mat_frame,
        Some(assembly),
    );
    let next_world = render_gpu::RenderWorldData {
        generation,
        catalog: Some(Arc::clone(&runtime.catalog)),
        prepared: Some(Arc::clone(&runtime.prepared)),
        world_products,
        ports: if skip_ports {
            existing_world.ports.clone()
        } else {
            Arc::new(ports)
        },
        static_geometry,
        sampler_table: samplers.cloned(),
        image_handles,
        sun_effects: sun_def,
    };
    let next_frame = render_gpu::RenderFrameData {
        skin_refused: skin_failure.reason.is_some(),
        skin_jobs: xmodel.skin_jobs.clone(),
        frame_products,
        generation,
        exec_frame,
        sun_shadow: mat_frame.sun_shadow,
        sun_effects: sun_frame,
        warm_pipelines,
        pipeline_world_materials: spawn_job.pipeline_world_materials.clone(),
        pipeline_smodel_materials: spawn_job.pipeline_smodel_materials.clone(),
        pipeline_mark_materials: fx_state.world_color_images.mark_materials.clone(),
        pipeline_demand_revision: spawn_job.pipeline_demand_revision,
        xmodel_vertices,
        xmodel_indices,
        xmodel_surface_ranges,
        xmodel_vertex_refusal,
        fx_vertices,
        fx_indices,
        fx_surface_ranges,
        fx_vertex_refusal,
        fx_revision,
        xmodel_revision,
        xmodel_topology_revision,
        particle_cloud_vertices,
        particle_cloud_indices,
        particle_cloud_surface_ranges,
        particle_cloud_template,
        particle_cloud_revision,
        mark_mesh_vertices,
        mark_mesh_indices,
        mark_mesh_surface_ranges,
        mark_mesh_revision,
        glass_mesh_vertices,
        glass_mesh_indices,
        glass_mesh_surface_ranges,
        glass_mesh_revision,
        glass_mesh_vertex_refusal,
        glass_mesh_bounds: glass_mesh
            .bounds_share
            .clone()
            .unwrap_or_else(|| Arc::new(Vec::new())),
    };
    let world = InstalledRenderWorld::new(next_world);
    *existing_frame = PublishedRenderFrame::seal(world, next_frame);
}

fn frame_submission_matches(
    inputs: Option<&render_frontend::assemble::drawsurf::FrameAssemblyInputs>,
    snapshot: &render_gpu::contracts::FrameProductsSnapshot,
    generation: render_frontend::assemble::drawsurf::MaterialGenerationId,
) -> bool {
    inputs.is_some_and(|inputs| {
        inputs.frame_id == snapshot.frame_id && inputs.catalog_generation == generation
    }) && snapshot.products().iter().all(|product| {
        matches!(product.status, render_gpu::contracts::FrameProductStatus::Missing(_))
            || product.generation_id == generation
    })
}

pub fn extract_image_handles(
    frontend: &RenderFrontendState,
    render: &mut render_gpu::NativeRenderShared,
) {
    let Some(handles) = frontend.runtime_image_handles.as_ref() else {
        render.image_handles = ExtractedRuntimeImageHandles::default();
        return;
    };
    render.image_handles.handles = handles.clone();
}

pub fn extract_postfx(
    frontend: &RenderFrontendState,
    render_state: &RenderState,
    render: &mut render_gpu::NativeRenderShared,
) {
    let extracted = &mut render.postfx;
    let runtime = Some(&frontend.material_generation);
    let samplers = render_state.sampler_table.as_ref();
    let film = &frontend.film_vision_view;
    let glow_dvars = &frontend.glow_dvars;
    let draw_method = &frontend.colour_draw_method;
    use render_frontend::assemble::drawsurf::postfx_plan::RuntimePostFxResources;
    let frame = &frontend.dof_frame;
    let water = &frontend.water_sheeting_view;
    let films = runtime.as_ref().and_then(|r| match &r.postfx {
        RuntimePostFxResources::Ready(films) => Some(films),
        _ => None,
    });
    match films {
        Some(films)
            if extracted.films.first().map(|f| f.generation)
                != films.first().map(|f| f.generation) =>
        {
            extracted.films = films
                .iter()
                .map(|film| render_gpu::ExtractedFilm {
                    name: film.name,
                    generation: film.generation,
                    catalog: std::sync::Arc::clone(&runtime.as_ref().expect("film owner").catalog),
                    port: render_gpu::AdmittedExactPort {
                        id: film.port.id(),
                        abi: film.port.shared_abi(),
                        module: film.port.shared_module(),
                        layout: film.port.shared_layout(),
                        clipped: film.port.clipped_modules(),
                        uber_class: None,
                    },
                    shell: film.shell.clone(),
                })
                .collect();
        }
        None => extracted.films.clear(),
        _ => {}
    }
    let blood = runtime.as_ref().and_then(|r| r.blood.as_ref());
    if extracted.blood.as_ref().map(|b| b.film.generation) != blood.map(|b| b.film.generation) {
        extracted.blood = blood.map(|blood| render_gpu::ExtractedBlood {
            film: render_gpu::ExtractedFilm {
                name: blood.film.name,
                generation: blood.film.generation,
                catalog: std::sync::Arc::clone(&runtime.as_ref().expect("blood owner").catalog),
                port: render_gpu::AdmittedExactPort {
                    id: blood.film.port.id(),
                    abi: blood.film.port.shared_abi(),
                    module: blood.film.port.shared_module(),
                    layout: blood.film.port.shared_layout(),
                    clipped: blood.film.port.clipped_modules(),
                    uber_class: None,
                },
                shell: blood.film.shell.clone(),
            },
            texture_slots: blood.texture_slots.clone(),
        });
    }
    extracted.water = water.current;
    extracted.vision = film.current;
    extracted.native_vision = film.native_vision;
    extracted.frame = render_gpu::DofFrame {
        dof: render_gpu::DepthOfField {
            view_model_start: frame.dof.view_model_start,
            view_model_end: frame.dof.view_model_end,
            near_start: frame.dof.near_start,
            near_end: frame.dof.near_end,
            far_start: frame.dof.far_start,
            far_end: frame.dof.far_end,
            near_blur: frame.dof.near_blur,
            far_blur: frame.dof.far_blur,
        },
        blur: film.blur,
        grading: film.grading,
        bias: frame.bias,
        scene_near: frame.scene_near,
        view_model_near: frame.view_model_near,
        glow: render_gpu::GlowFrame {
            r_glow: glow_dvars.enable || film.script_forced,
            r_fullbright: !film.script_forced
                && matches!(
                    *draw_method,
                    render_frontend::assemble::drawsurf::ColourDrawMethod::Fullbright
                ),
            ..render_gpu::GlowFrame::from_vision(extracted.vision)
        },
    };
    extracted.sampler = samplers.as_ref().and_then(|s| s.decode(0x62).ok());
    extracted.depth_sampler = samplers.as_ref().and_then(|s| s.decode(0x61).ok());
}
