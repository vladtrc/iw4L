use glam::{Mat4, Vec3};

use crate::contracts::{
    MaterialExecFrame, RetainedDrawItem, RetainedDrawKind, host_viewmodel_render_fx_flags,
};
use crate::drawsurf::backend::overlay::{
    IdentityViewMatrices, OverlayCodeNeed, apply_shadowable_light,
    overlay_code_mesh_tess_code_constants, overlay_particle_cloud_tess_code_constants,
    overlay_shadowable_light_attenuation, overlay_smodel_tess_code_constants,
    overlay_viewmodel_depth_hack, overlay_world_matrix_cached,
};
use asset_material::runtime::{
    LayeredCodeSources, MaterialDrawKey, MaterialExecution, MaterialPassRows, MaterialRefusal,
    PreparedMaterialTable, RuntimeCodeSources, RuntimeMaterialCatalog, TechType,
    prepared_material_rows,
};

#[derive(Clone, Copy)]
pub struct MaterialExecView<'a> {
    pub catalog: &'a RuntimeMaterialCatalog,
    pub prepared: &'a PreparedMaterialTable,
    pub frame: &'a MaterialExecFrame,

    pub clip_from_world: Option<Mat4>,

    pub view_from_world: Option<Mat4>,

    pub code_sources: &'a RuntimeCodeSources,

    pub view_origin: Vec3,
    pub identity_matrices: IdentityViewMatrices,
}

impl<'a> MaterialExecView<'a> {
    pub fn camera(
        catalog: &'a RuntimeMaterialCatalog,
        prepared: &'a PreparedMaterialTable,
        frame: &'a MaterialExecFrame,
    ) -> Self {
        Self {
            catalog,
            prepared,
            frame,
            clip_from_world: frame.clip_from_world,
            view_from_world: frame.view_from_world,
            code_sources: &frame.code_sources,
            view_origin: frame.view_origin,
            identity_matrices: IdentityViewMatrices::compute(
                frame.view_origin,
                frame.clip_from_world,
                frame.view_from_world,
            ),
        }
    }

    /// The camera for a draw tagged `tag` (`PortalView::surface_tag`): the
    /// tagged world's own when it has one, else this one.
    pub fn in_world(self, tag: u8) -> Self {
        let Some(camera) = tag
            .checked_sub(1)
            .and_then(|world| self.frame.world_cameras.get(usize::from(world)))
            .and_then(Option::as_ref)
        else {
            return self;
        };
        Self {
            clip_from_world: Some(camera.clip_from_world),
            view_from_world: Some(camera.view_from_world),
            code_sources: &camera.code_sources,
            view_origin: camera.view_origin,
            identity_matrices: IdentityViewMatrices::compute(
                camera.view_origin,
                Some(camera.clip_from_world),
                Some(camera.view_from_world),
            ),
            ..self
        }
    }

    pub fn shadow_partition(
        catalog: &'a RuntimeMaterialCatalog,
        prepared: &'a PreparedMaterialTable,
        frame: &'a MaterialExecFrame,
        clip_from_world: Mat4,
        view_from_world: Mat4,
        code_sources: &'a RuntimeCodeSources,
    ) -> Self {
        Self {
            catalog,
            prepared,
            frame,
            clip_from_world: Some(clip_from_world),
            view_from_world: Some(view_from_world),
            code_sources,
            view_origin: frame.view_origin,
            identity_matrices: IdentityViewMatrices::compute(
                frame.view_origin,
                Some(clip_from_world),
                Some(view_from_world),
            ),
        }
    }
}

pub fn draw_material_key(draw: &RetainedDrawItem) -> MaterialDrawKey {
    MaterialDrawKey::new(draw.key, draw.material_rank).with_material_id(draw.material_id)
}

fn xmodel_depth_hack(key: u64) -> bool {
    host_viewmodel_render_fx_flags(dpvs_iw4::GfxDrawSurf { packed: key }.object_id()) != 0
}

fn per_surface_reflection_sh(
    frame: &MaterialExecFrame,
    draw: &RetainedDrawItem,
) -> Option<(u8, [[f32; 4]; 3])> {
    let probe = draw.surface_samplers.reflection_probe?.0;
    let sh = (*frame.reflection_probe_sh.get(usize::from(probe))?)?;
    Some((probe, sh))
}

pub fn lighting_binding_lists() -> &'static (Vec<u16>, Vec<u16>) {
    static LISTS: std::sync::OnceLock<(Vec<u16>, Vec<u16>)> = std::sync::OnceLock::new();
    LISTS.get_or_init(|| {
        let mut refl = Vec::new();
        let mut grid = Vec::new();
        for b in asset_material::runtime::material_lighting_bindings() {
            refl.extend_from_slice(b.reflection_sh);
            grid.extend_from_slice(b.grid_sh);
        }
        (refl, grid)
    })
}

fn overlay_reflection_sh(
    frame: &MaterialExecFrame,
    draw: &RetainedDrawItem,
    scratch: &mut RuntimeCodeSources,
) {
    if let Some((_, sh)) = per_surface_reflection_sh(frame, draw) {
        let refl = &lighting_binding_lists().0;
        for chunk in refl.chunks_exact(3) {
            for (&index, row) in chunk.iter().zip(sh) {
                scratch.set_constant_rows(index, &[row.map(f32::to_bits)]);
            }
        }
    }
}

fn overlay_smodel_lighting_sh(
    frame: &MaterialExecFrame,
    draw: &RetainedDrawItem,
    scratch: &mut RuntimeCodeSources,
) {
    let sh = match draw.kind {
        RetainedDrawKind::Smodel { placement, .. } => frame
            .smodel_lighting_sh
            .get(placement as usize)
            .copied()
            .flatten(),
        RetainedDrawKind::XModel {
            lighting_handle, ..
        } => u16::try_from(lighting_handle)
            .ok()
            .and_then(|handle| {
                lighting_iw4::model_lighting_cache_slot(frame.xmodel_lighting_base, handle)
            })
            .and_then(|slot| {
                frame
                    .xmodel_lighting_sh
                    .get(slot as usize)
                    .copied()
                    .flatten()
            }),
        _ => return,
    };
    let sh = sh.unwrap_or([[1.0, 1.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0], [0.0; 4]]);
    let grid = &lighting_binding_lists().1;
    for chunk in grid.chunks_exact(3) {
        for (&index, row) in chunk.iter().zip(sh) {
            scratch.set_constant_rows(index, &[row.map(f32::to_bits)]);
        }
    }
}

fn draw_code_world_from_local(kind: &RetainedDrawKind) -> Mat4 {
    match *kind {
        RetainedDrawKind::Smodel {
            stream: Some(lighting_iw4::SmodelSurfPath::Skinned),
            ..
        } => Mat4::IDENTITY,
        RetainedDrawKind::World {
            world_from_local, ..
        }
        | RetainedDrawKind::Smodel {
            world_from_local, ..
        }
        | RetainedDrawKind::XModel {
            world_from_local, ..
        } => world_from_local,
        _ => Mat4::IDENTITY,
    }
}

/// Fill only the draw-specific code constants named by its prepared pass rows.
fn overlay_draw_execution(
    runtime: MaterialExecView<'_>,
    draw: &RetainedDrawItem,
    scratch: &mut RuntimeCodeSources,
    need: OverlayCodeNeed,
) -> Result<(), MaterialRefusal> {
    let inv_image_height = runtime.frame.inv_image_height;
    scratch.begin_overlay();
    overlay_reflection_sh(runtime.frame, draw, scratch);
    overlay_smodel_lighting_sh(runtime.frame, draw, scratch);
    apply_shadowable_light(
        scratch,
        draw.key,
        runtime.frame,
        runtime.catalog,
        runtime.view_origin,
    )?;
    match draw.kind {
        RetainedDrawKind::World {
            world_from_local, ..
        } => {
            overlay_world_matrix_cached(
                scratch,
                runtime.view_origin,
                world_from_local,
                runtime.clip_from_world,
                runtime.view_from_world,
                &runtime.identity_matrices,
                need,
            );
        }
        RetainedDrawKind::Smodel {
            lighting_handle,
            packed_lighting,
            ..
        }
        | RetainedDrawKind::XModel {
            lighting_handle,
            packed_lighting,
            ..
        } => {
            overlay_world_matrix_cached(
                scratch,
                runtime.view_origin,
                draw_code_world_from_local(&draw.kind),
                runtime.clip_from_world,
                runtime.view_from_world,
                &runtime.identity_matrices,
                need,
            );
            overlay_smodel_tess_code_constants(
                scratch,
                lighting_handle,
                inv_image_height,
                packed_lighting,
                need,
            );
            if matches!(draw.kind, RetainedDrawKind::XModel { .. })
                && xmodel_depth_hack(draw.key)
                && let Some(clip) = runtime.frame.viewmodel_clip_from_world
            {
                overlay_viewmodel_depth_hack(
                    scratch,
                    clip,
                    runtime.view_origin,
                    draw_code_world_from_local(&draw.kind),
                );
            }
        }
        RetainedDrawKind::ParticleCloud { clouds, .. } => {
            overlay_particle_cloud_tess_code_constants(
                scratch,
                runtime.view_origin,
                &clouds,
                runtime.clip_from_world,
                runtime.view_from_world,
                runtime.frame.clip_from_view,
                runtime.frame.outdoor.as_ref(),
            );
        }
        RetainedDrawKind::CodeMesh {
            args,
            arg_count,
            viewmodel,
            ..
        } => {
            if arg_count != 0 {
                overlay_code_mesh_tess_code_constants(scratch, &args[..usize::from(arg_count)]);
            }
            if viewmodel && let Some(clip) = runtime.frame.viewmodel_clip_from_world {
                overlay_viewmodel_depth_hack(scratch, clip, runtime.view_origin, Mat4::IDENTITY);
            }
        }
        RetainedDrawKind::Glass {
            lighting_handle, ..
        }
        | RetainedDrawKind::MarkMesh {
            lighting_handle, ..
        } => {
            overlay_smodel_tess_code_constants(
                scratch,
                lighting_handle,
                inv_image_height,
                None,
                need,
            );
        }
    }
    Ok(())
}

fn validate_draw_light(
    view: MaterialExecView<'_>,
    draw: &RetainedDrawItem,
) -> Result<(), MaterialRefusal> {
    let scene_light = dpvs_iw4::GfxDrawSurf { packed: draw.key }.scene_light_index();
    if scene_light != 0
        && view
            .frame
            .primary_lights
            .get(usize::from(scene_light))
            .is_some()
    {
        view.frame
            .local_light_bindings
            .get(usize::from(scene_light))
            .ok_or(MaterialRefusal::MissingLightBindings { scene_light })?
            .validate_generation(view.catalog)?;
    }
    Ok(())
}

/// Binds one prepared row to the actual draw's code sources. No run,
/// placement overlay sharing, or cloned material pass cache.
#[derive(Debug, Default)]
pub struct MaterialDrawExecutor {
    scratch: RuntimeCodeSources,
    execution: Option<MaterialExecution>,
}

impl MaterialDrawExecutor {
    pub fn begin_list(&mut self) {
        self.scratch.reset_overlay();
        self.execution = None;
    }

    pub fn execute_structured(
        &mut self,
        view: MaterialExecView<'_>,
        draw: &RetainedDrawItem,
        tech_type: TechType,
        all_structured: impl FnOnce(&MaterialPassRows) -> bool,
    ) -> Result<(), MaterialRefusal> {
        self.execute_admitted_structured(view, draw, tech_type, None, all_structured)
    }

    pub fn execute_admitted_structured(
        &mut self,
        view: MaterialExecView<'_>,
        draw: &RetainedDrawItem,
        tech_type: TechType,
        admitted: Option<&Result<MaterialPassRows, MaterialRefusal>>,
        all_structured: impl FnOnce(&MaterialPassRows) -> bool,
    ) -> Result<(), MaterialRefusal> {
        validate_draw_light(view, draw)?;
        let mut execution = self
            .execution
            .take()
            .unwrap_or_else(MaterialExecution::vacant);
        let resolved;
        let rows = match admitted {
            Some(Ok(rows)) => rows,
            Some(Err(cause)) => return Err(cause.clone()),
            None => {
                resolved = prepared_material_rows(
                    view.catalog,
                    view.prepared,
                    draw_material_key(draw),
                    tech_type,
                    draw.kind.material_vertex_type(),
                )?;
                &resolved
            }
        };
        if all_structured(rows) {
            // Structured shaders read transforms, view globals, and lights from GPU
            // scene storage buffers directly — only per-draw code samplers (light
            // attenuation texture) need binding.
            let scene_light = dpvs_iw4::GfxDrawSurf { packed: draw.key }.scene_light_index();
            if scene_light != 0 {
                self.scratch.begin_overlay();
                overlay_shadowable_light_attenuation(&mut self.scratch, draw.key, view.frame);
                let sources = LayeredCodeSources {
                    base: view.code_sources,
                    overlay: &self.scratch,
                };
                execution.rebind_into(rows, view.catalog, &sources, true)?;
            } else {
                execution.rebind_into(rows, view.catalog, view.code_sources, true)?;
            }
        } else {
            overlay_draw_execution(
                view,
                draw,
                &mut self.scratch,
                OverlayCodeNeed::from_mask(rows.code_constant_mask),
            )?;
            let sources = LayeredCodeSources {
                base: view.code_sources,
                overlay: &self.scratch,
            };
            execution.rebind_into(rows, view.catalog, &sources, false)?;
        }
        self.execution = Some(execution);
        Ok(())
    }

    pub fn execution(&self) -> &MaterialExecution {
        self.execution
            .as_ref()
            .expect("execution() after a refused draw")
    }

    pub fn overlay_for_cached_flat<'a>(
        &'a mut self,
        view: MaterialExecView<'a>,
        draw: &RetainedDrawItem,
        need: OverlayCodeNeed,
        needs_reflection_sh: bool,
        needs_grid_sh: bool,
        needs_light: bool,
    ) -> Result<LayeredCodeSources<'a>, MaterialRefusal> {
        validate_draw_light(view, draw)?;
        self.scratch.begin_overlay();
        if needs_reflection_sh {
            overlay_reflection_sh(view.frame, draw, &mut self.scratch);
        }
        if needs_grid_sh {
            overlay_smodel_lighting_sh(view.frame, draw, &mut self.scratch);
        }
        if needs_light {
            apply_shadowable_light(
                &mut self.scratch,
                draw.key,
                view.frame,
                view.catalog,
                view.view_origin,
            )?;
        }
        match draw.kind {
            RetainedDrawKind::World {
                world_from_local, ..
            } => {
                overlay_world_matrix_cached(
                    &mut self.scratch,
                    view.view_origin,
                    world_from_local,
                    view.clip_from_world,
                    view.view_from_world,
                    &view.identity_matrices,
                    need,
                );
            }
            RetainedDrawKind::Smodel {
                lighting_handle,
                packed_lighting,
                ..
            } => {
                overlay_world_matrix_cached(
                    &mut self.scratch,
                    view.view_origin,
                    draw_code_world_from_local(&draw.kind),
                    view.clip_from_world,
                    view.view_from_world,
                    &view.identity_matrices,
                    need,
                );
                overlay_smodel_tess_code_constants(
                    &mut self.scratch,
                    lighting_handle,
                    view.frame.inv_image_height,
                    packed_lighting,
                    need,
                );
            }
            _ => unreachable!("cached flat only admits World and Smodel"),
        }
        Ok(LayeredCodeSources {
            base: view.code_sources,
            overlay: &self.scratch,
        })
    }
}
