use crate::WorldPipelineWarmup;
use crate::contracts::native_camera::NativeFrameViews;

use super::*;

fn adapt_admitted_port(port: &crate::AdmittedExactPort) -> ExactColourPortGpu {
    assert_eq!(
        port.wgpu_layout().bind_entries,
        asset_material::runtime::standard_pass_bind_entries(),
        "admitted material does not match the shared binding ABI",
    );
    let vertex_buffers = crate::vertex_layouts_from_contract(port.wgpu_layout());
    ExactColourPortGpu {
        vertex_buffers,
        port: port.clone(),
    }
}

pub(super) fn init_or_update_pipeline(
    world: Option<&InstalledRenderWorld>,
    pipeline: &mut ExactColourPipeline,
) {
    let Some(world) = world else {
        return;
    };
    if world.ports.is_empty() {
        if !pipeline.ports.is_empty() {
            pipeline.ports.clear();
            pipeline.by_id.clear();
        }
        return;
    }
    if pipeline.generation == world.generation && pipeline.ports.len() == world.ports.len() {
        return;
    }
    pipeline.ports = world.ports.iter().map(adapt_admitted_port).collect();
    pipeline.generation = world.generation;
    pipeline.rebuild_index();
}

#[expect(
    clippy::type_complexity,
    reason = "Explicit native GPU preparation inputs."
)]
pub(super) fn kick_extracted_colour_pipelines(
    views: &NativeFrameViews,
    frame: &PublishedRenderFrame,
    device: &NativeDevice,
    registry: &mut ExactPipelineRegistry,
    pipeline: &ExactColourPipeline,
    kicked: &mut ExactPipelineKickCache,
    warmup: &mut WorldPipelineWarmup,
) {
    let extracted = ExtractedColourRefs::new(frame);

    let _warmup = perf::span!("exact_pipeline_warmup", "iw4l.render");
    let initialized = kick_admitted_pipelines(extracted, views, device, registry, pipeline, kicked);
    registry.flush(device);
    if frame.warm_pipelines {
        // The loading overlay keeps the readiness gate closed while workers build.
        registry.poll_pending();
    } else {
        registry.finish_pending();
    }
    if initialized {
        *warmup = WorldPipelineWarmup {
            initialized: true,
            total: kicked.current.len() as u32,
            ready: kicked
                .current
                .iter()
                .filter(|slot| registry.ready(**slot).is_some())
                .count() as u32,
        };
    }
    if warmup.initialized && warmup.ready == warmup.total && !kicked.sources_released {
        registry.complete_warmup();
        for port in &pipeline.ports {
            port.port.module.release_clean_pages();
            for clipped in port.port.clipped.iter().flatten() {
                clipped.release_clean_pages();
            }
        }
        kicked.sources_released = true;
    }
}

#[expect(
    clippy::type_complexity,
    reason = "Explicit native GPU preparation inputs."
)]
fn kick_admitted_pipelines(
    extracted: ExtractedColourRefs<'_>,
    views: &NativeFrameViews,
    device: &NativeDevice,
    registry: &mut ExactPipelineRegistry,
    pipeline: &ExactColourPipeline,
    kicked: &mut ExactPipelineKickCache,
) -> bool {
    let Some((_, prepared_table)) = exec_tables(extracted) else {
        return false;
    };

    let mut view_sig: Vec<(TextureFormat, u32)> = views
        .values()
        .filter_map(|view| {
            view.scene.as_ref()?;
            Some((
                view.target.as_ref()?.main_texture_format(),
                view.msaa.samples(),
            ))
        })
        .fold(Vec::new(), |mut signatures, signature| {
            if !signatures.contains(&signature) {
                signatures.push(signature);
            }
            signatures
        });
    if view_sig.is_empty() {
        view_sig.push(crate::LENS_VIEW_SIGNATURE);
    }
    let generation_changed = kicked.generation != Some(extracted.world.generation);
    let views_changed = kicked.views != view_sig;
    let portal_mode = extracted
        .frame
        .exec_frame
        .portal
        .as_ref()
        .map(|_| super::portal_scene::exit_clip_mode(device.wgpu_device()));
    let demand_changed = kicked.demand_revision != extracted.frame.pipeline_demand_revision
        || kicked.portal_mode != portal_mode
        || !Arc::ptr_eq(
            &kicked.mark_materials,
            &extracted.frame.pipeline_mark_materials,
        );
    if generation_changed || views_changed {
        kicked.sources_released = false;
        if kicked.generation == Some(extracted.world.generation)
            && kicked.views == [crate::LENS_VIEW_SIGNATURE]
        {
            diag::warn!(
                World,
                "exact pipelines: lens view is {:?}, spawn_world declares {:?}; {} slots were walked for the wrong target",
                view_sig,
                crate::LENS_VIEW_SIGNATURE,
                kicked.current.len()
            );
        }

        kicked.current.clear();
        kicked.scheduled.clear();
        kicked.generation = Some(extracted.world.generation);
        kicked.views = view_sig.clone();
        kicked.schedule_admitted_pipelines(
            extracted,
            prepared_table,
            &view_sig,
            registry,
            pipeline,
            device,
        );
        kicked.demand_revision = extracted.frame.pipeline_demand_revision;
        kicked.portal_mode = portal_mode;
        kicked.mark_materials = extracted.frame.pipeline_mark_materials.clone();
        diag::info!(
            World,
            "exact pipelines: working set={} modules held={} tasks in flight={}",
            kicked.current.len(),
            registry.module_n(),
            registry.building_n()
        );
    } else if demand_changed {
        kicked.sources_released = false;
        let before = kicked.current.len();
        kicked.schedule_admitted_pipelines(
            extracted,
            prepared_table,
            &view_sig,
            registry,
            pipeline,
            device,
        );
        kicked.demand_revision = extracted.frame.pipeline_demand_revision;
        kicked.portal_mode = portal_mode;
        kicked.mark_materials = extracted.frame.pipeline_mark_materials.clone();
        diag::info!(
            World,
            "exact pipelines: demand revision={} added={} working set={}",
            extracted.frame.pipeline_demand_revision,
            kicked.current.len().saturating_sub(before),
            kicked.current.len()
        );
    }
    true
}

impl ExactPipelineKickCache {
    fn schedule_admitted_pipelines(
        &mut self,
        extracted: ExtractedColourRefs<'_>,
        prepared_table: &asset_material::runtime::PreparedMaterialTable,
        view_sig: &[(TextureFormat, u32)],
        registry: &mut ExactPipelineRegistry,
        pipeline: &ExactColourPipeline,
        device: &NativeDevice,
    ) {
        let scheduled = &mut self.scheduled;
        let current = &mut self.current;
        let lights = &extracted.frame.exec_frame.primary_lights;
        let has_spot_primary = lights.is_empty()
            || lights
                .iter()
                .any(|l| l.light_type == lighting_iw4::GFX_LIGHT_TYPE_SPOT);
        let has_omni_primary = lights.is_empty()
            || lights
                .iter()
                .any(|l| l.light_type == lighting_iw4::GFX_LIGHT_TYPE_OMNI);
        let mut techs = Vec::with_capacity(16);
        // Only standard lit rows are reachable (iw4L never emits surf_type 3 or 4,
        // and spot primary lights always request shadow maps in colour_lit_technique).
        techs.extend([9u8, 10, 0x0b, 0x0c, 0x0d, 0x0e]);
        if has_spot_primary {
            techs.extend([0x11, 0x12]);
        }
        if has_omni_primary {
            techs.extend([0x13, 0x14]);
        }
        // The local-light product can become populated after the
        // map overlay has gone away. Its actual additive techniques
        // are distinct from the lit base-row variants.
        techs.extend([
            super::super::SUN_SHADOW_CASTER_TECH,
            asset_iw4::TECHNIQUE_UNLIT as u8,
            5,
            lighting_iw4::TECHNIQUE_LIGHT_SPOT,
            lighting_iw4::TECHNIQUE_LIGHT_OMNI,
            lighting_iw4::TECHNIQUE_LIGHT_SPOT_SHADOW,
        ]);
        for (main_format, samples) in view_sig.iter().copied() {
            for &tech in &techs {
                let shadow = tech == super::super::SUN_SHADOW_CASTER_TECH;
                for (material, prepared_pass) in
                    prepared_table.passes_for_tech(super::super::TechType(tech))
                {
                    let state =
                        super::super::state::GfxPassState::from_prepared(prepared_pass.state);
                    let state0 = state.apply_change_state_0_host(false);
                    let state1 = state.apply_change_state_1_host();
                    for port in prepared_pass.port.iter().flatten() {
                        let target = exact_colour_target_format(
                            if shadow {
                                SHADOWMAP_SUN_COLOR_FORMAT
                            } else {
                                main_format
                            },
                            state0,
                            samples,
                            !shadow
                                && pipeline.get(*port).is_some_and(|port| {
                                    port.port.module.structured && !port.port.abi().depth_to_colour
                                }),
                        );
                        use asset_iw4::vertex_decl::{
                            PACKED_VERTEX_TYPE, STATICMODELCACHE_VERTEX_TYPE,
                        };
                        let mark_material = extracted
                            .frame
                            .pipeline_mark_materials
                            .contains(&material.0);
                        if tech != 5 && port.vertex_type != PACKED_VERTEX_TYPE && !mark_material {
                            let used = if port.vertex_type == STATICMODELCACHE_VERTEX_TYPE {
                                extracted
                                    .frame
                                    .pipeline_smodel_materials
                                    .contains(&material.0)
                            } else {
                                extracted
                                    .frame
                                    .pipeline_world_materials
                                    .contains(&material.0)
                            };
                            if !used {
                                continue;
                            }
                        }
                        let key = ExactColourPipelineKey {
                            target,
                            depth_format: if shadow {
                                SHADOWMAP_SUN_DEPTH_FORMAT
                            } else {
                                SCENE_DEPTH_FORMAT
                            },
                            samples: if shadow { 1 } else { samples },
                            state0,
                            state1,
                            port: *port,
                            mark_mesh: false,
                            forward_z: shadow,
                            portal_stencil: false,
                            exit_clip: None,
                        };
                        if scheduled.insert(key) {
                            current.push(request_exact_pipeline(registry, pipeline, device, key));
                        }
                        // Decal rows use the packed shader declaration on a world-stride
                        // vertex stream. Admit that exact variant at map publication.
                        let mark_key =
                            (!shadow && mark_material && port.vertex_type == PACKED_VERTEX_TYPE)
                                .then_some(ExactColourPipelineKey {
                                    mark_mesh: true,
                                    ..key
                                });
                        if let Some(mark_key) = mark_key
                            && scheduled.insert(mark_key)
                        {
                            current
                                .push(request_exact_pipeline(registry, pipeline, device, mark_key));
                        }
                        // Portal variants are prepared for every admitted scene/mark
                        // material and every packed dynamic-model material, before
                        // the loading overlay releases the camera.
                        if let Some(mode) = extracted
                            .frame
                            .exec_frame
                            .portal
                            .as_ref()
                            .map(|_| super::portal_scene::exit_clip_mode(device.wgpu_device()))
                        {
                            let scene_material = extracted
                                .frame
                                .pipeline_world_materials
                                .contains(&material.0)
                                || extracted
                                    .frame
                                    .pipeline_smodel_materials
                                    .contains(&material.0)
                                || mark_material
                                || port.vertex_type == PACKED_VERTEX_TYPE;
                            if scene_material {
                                let clipped = pipeline.get(*port).is_some_and(|port| {
                                    port.port.clipped[usize::from(
                                        mode == d3d9_sm3::ExitClipMode::FragmentDiscard,
                                    )]
                                    .is_some()
                                });
                                for base in std::iter::once(key).chain(mark_key) {
                                    if !shadow {
                                        let portal_key = ExactColourPipelineKey {
                                            portal_stencil: true,
                                            ..base
                                        };
                                        if scheduled.insert(portal_key) {
                                            current.push(request_exact_pipeline(
                                                registry, pipeline, device, portal_key,
                                            ));
                                        }
                                    }
                                    if clipped {
                                        let portal_key = ExactColourPipelineKey {
                                            portal_stencil: !shadow,
                                            exit_clip: Some(mode),
                                            ..base
                                        };
                                        if scheduled.insert(portal_key) {
                                            current.push(request_exact_pipeline(
                                                registry, pipeline, device, portal_key,
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
