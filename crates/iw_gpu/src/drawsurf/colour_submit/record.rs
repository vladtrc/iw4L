use super::encode::{ColourPassInputs, RecordMesh};
use super::*;
use crate::contracts::native_camera::FrameCamera;

pub(super) struct ColourFrameSource<'w> {
    frame: &'w PublishedRenderFrame,
    support: &'w crate::SkinSupport,
    skin_failure: &'w crate::contracts::SkinFailure,
    geometry: &'w ExactColourGeometry,
}

pub(super) struct ColourPassBindings<'w> {
    pipeline: &'w ExactColourPipeline,
    registry: &'w ExactPipelineRegistry,
    device: &'w NativeDevice,
    queue: &'w NativeQueue,
    binding_cache: &'w ExactColourBindingCache,
    camera_scene: &'w SceneGpuBuffers,
}

pub(super) struct ColourShadowRecorder<'w> {
    shadow_binding: &'w ExactShadowBindingCache,
    shadow_scene: &'w SceneGpuBuffers,
    static_draws: &'w SunStaticPreparation,
    shadow_scratch: &'w mut ShadowSubmitScratch,
    shadow_table: &'w mut ShadowTextureTable,
}

pub(super) struct ColourSubmitAccounting<'w> {
    working_set: &'w mut crate::ColourWorkingSet,
}

pub(super) struct ColourPassRecorder<'w> {
    cam: &'w mut CameraPrepareState,
    scratch: &'w mut ColourSubmitScratch,
    indirect: &'w mut super::indirect::ExactIndirectDraws,
    gpu_cull: &'w mut super::gpu_cull::GpuFrustumCuller,
    compact: &'w mut super::indirect_compact::GpuIndirectCompactor,
    floatz: &'w mut ExactFloatZResolve,
    resolved_scene: &'w super::super::resolved_scene::ResolvedScene,
    texture_table: &'w mut SceneTextureTable,
}

impl ColourFrameSource<'_> {
    fn skin_refused(&self) -> bool {
        self.support.resident_budget == 0
            || self.frame.skin_refused
            || self.skin_failure.reason.is_some()
    }
}

impl ColourPassBindings<'_> {
    fn has_ports(&self) -> bool {
        !self.pipeline.ports.is_empty()
    }
    fn texture_layout(&self) -> &crate::resources::pipeline::BindingLayout {
        texture_table_layout(self.pipeline).expect("ports are non-empty above")
    }
}

impl ColourSubmitAccounting<'_> {
    fn begin(&mut self) {
        *self.working_set = crate::ColourWorkingSet::default();
    }
}

impl ColourShadowRecorder<'_> {
    fn record(
        &mut self,
        bindings: &ColourPassBindings,
        geometry: &ExactColourGeometry,
        skinned: RecordMesh<'_>,
        indirect: Option<super::gpu_cull::SunIndirectViews<'_>>,
        context: &mut RenderContext,
    ) -> shadow_prepare::ShadowSubmitResult {
        self.shadow_scratch.record(
            shadow_prepare::ShadowRecorder {
                pipeline: &bindings.pipeline,
                registry: &bindings.registry,
                geometry,
                device: &bindings.device,
                table: &mut self.shadow_table,
                context,
            },
            skinned,
            self.shadow_scene,
            self.static_draws,
            indirect,
        )
    }
}

impl ColourPassRecorder<'_> {
    /// Freeze the actual camera slot domain before visibility dispatch.
    /// On a shadow refusal the filtered domain is republished explicitly.
    fn publish_camera(
        &mut self,
        prepared: &mut Vec<PreparedExactDraw>,
        portal: bool,
        distinct_srgb: bool,
        clip: Option<glam::Mat4>,
        bindings: &ColourPassBindings,
    ) {
        let revision = self.scratch.prepared_revision;
        if self.scratch.recorded_revision != Some(revision) {
            if !portal {
                self.scratch
                    .retained_pass_runs
                    .rebuild(prepared, distinct_srgb);
            }
            let mut deps = super::ShadowProductDependencies::NONE;
            for draw in prepared.iter() {
                deps.merge(draw.shadow_dependencies);
            }
            self.scratch.recorded_dependencies = deps;
            self.scratch.recorded_revision = Some(revision);
        }
        self.indirect.publish(
            prepared,
            revision,
            clip.is_none(),
            &bindings.device,
            &bindings.queue,
        );
    }

    fn record(
        mut self,
        view: &FrameCamera,
        source: ColourFrameSource,
        bindings: ColourPassBindings,
        mut shadow: ColourShadowRecorder,
        mut accounting: ColourSubmitAccounting,
        context: &mut RenderContext,
    ) {
        if source.skin_refused() {
            return;
        }
        let extracted = ExtractedColourRefs::new(&source.frame);
        let products = &extracted.frame.frame_products;
        let _colour_submit = perf::span!("colour_submit", "iw4l.render");

        accounting.begin();
        if !bindings.has_ports() {
            return;
        }
        if extracted.world.sampler_table.is_none() {
            return;
        }

        let scene_epoch = self.scratch.prepared_scene_epoch;
        let shadow_epoch = shadow.shadow_scratch.prepared_shadow_epoch;
        let table_epoch_ok = scene_epoch.generation == extracted.world.generation
            && bindings.binding_cache.generation == extracted.world.generation
            && shadow.shadow_binding.generation == extracted.world.generation
            && bindings.camera_scene.generation == extracted.world.generation
            && shadow.shadow_table.epoch() == shadow_epoch
            && self.texture_table.epoch() == scene_epoch;
        if !table_epoch_ok {
            diag::error!(
                World,
                "drawsurf colour submit: prepared work is from another table epoch (extracted={:?} binding_cache={:?} shadow_binding={:?} arena={:?} prepared_scene={scene_epoch:?} prepared_shadow={shadow_epoch:?} scene={:?} shadow={:?}) — prepare did not run before record; refusing to record against a table this frame never numbered",
                extracted.world.generation,
                bindings.binding_cache.generation,
                shadow.shadow_binding.generation,
                bindings.camera_scene.generation,
                self.texture_table.epoch(),
                shadow.shadow_table.epoch(),
            );
            return;
        }
        let colour = products.0.product(FrameProductKind::Colour);
        let light = products.0.product(FrameProductKind::Light);
        let emissive = products.0.product(FrameProductKind::Emissive);
        let tess = source
            .geometry
            .upload_skinned(&bindings.device, context.command_encoder());
        let skinned = tess.as_record_mesh();
        let camera_ready = self.cam.active
            && view.target.is_some()
            && view.depth.is_some()
            && !(colour.camera_draw_count() == 0
                && light.camera_draw_count() == 0
                && emissive.camera_draw_count() == 0);
        let exec_frame = &extracted.frame.exec_frame;
        let portal = exec_frame.portal.is_some();
        // Portal rows are admitted in their unfolded spaces, never by the root frustum.
        let cull_clip = exec_frame.clip_from_world.filter(|_| !portal);
        let distinct_srgb = view.target.as_ref().is_some_and(|t| {
            let fmt = t.main_texture_format();
            fmt.add_srgb_suffix() != fmt
        });
        let first_record = self.scratch.recorded_revision != Some(self.scratch.prepared_revision);
        let mut prepared = camera_ready.then(|| std::mem::take(&mut self.scratch.prepared));
        if let Some(rows) = prepared.as_mut() {
            self.publish_camera(rows, portal, distinct_srgb, cull_clip, &bindings);
        }
        let camera_cull = prepared.as_ref().and_then(|rows| {
            let (args, clip) = self.indirect.buffer().zip(cull_clip)?;
            Some(super::gpu_cull::CameraCull {
                draws: rows,
                revision: self.scratch.prepared_revision,
                bounds_delta_from: self.scratch.bounds_delta_from,
                changed_bounds: &self.scratch.changed_bounds,
                args,
                clip,
                lod: products.0.camera_lod.as_ref(),
                authored_planes: &products.0.camera_model_planes,
            })
        });
        // Both sun cascades and the ordinary camera consume the same compute pass.
        // Cached shadow maps have no sun rows; portal cameras have no camera rows.
        let sun_cull = shadow.shadow_scratch.sun_cull(
            shadow.static_draws,
            products
                .0
                .product(FrameProductKind::SunShadow)
                .sun_lod
                .as_ref(),
        );
        let sun_indirect = self.gpu_cull.dispatch(
            camera_cull,
            Some(sun_cull),
            &bindings.device,
            &bindings.queue,
            context.command_encoder(),
        );
        let shadow_prepare::ShadowSubmitResult {
            sun: sun_submit,
            spot: spot_submit,
            ..
        } = shadow.record(&bindings, &source.geometry, skinned, sun_indirect, context);
        perf::counter!(
            "spot_shadow_cache_hit",
            "iw4l.render",
            f64::from(spot_submit.cache_hits)
        );
        perf::counter!(
            "spot_shadow_updates",
            "iw4l.render",
            f64::from(spot_submit.updates)
        );
        if spot_submit.miss > 0 {
            perf::instant!("spot_shadow_refusal", "iw4l.render", |ctx| {
                ctx.arg("count", i64::from(spot_submit.miss));
                ctx.arg("cause", spot_submit.cause.as_deref().unwrap_or("unknown"));
            });
        }
        let Some(prepared) = prepared else {
            return;
        };
        let target = view.target.as_ref().expect("camera target checked");
        let depth = view.depth.as_ref().expect("camera depth checked");
        let extracted_view = &view.view;
        let ready_draws = self.cam.ready_draws;
        let mut refused_draws = self.cam.refused_draws;
        let mut pipeline_not_ready = self.cam.pipeline_not_ready;
        let needs_floatz = self.cam.needs_floatz;
        let needs_resolved_scene = self.cam.needs_resolved_scene;
        let sun_shadow_produced = sun_submit.gpu != 0;
        let spot_shadow_produced = spot_submit.slots != 0 || spot_submit.gpu != 0;
        let deps = self.scratch.recorded_dependencies;
        if (deps.sun && !sun_shadow_produced) || (deps.spot && !spot_shadow_produced) {
            // Required frame products are an admission contract. Never
            // rewrite the admitted draw domain after its indirect dispatch.
            diag::warn_once!(
                World,
                "camera frame refused: required shadow content unavailable"
            );
            self.gpu_cull.invalidate_visibility();
            self.compact.invalidate();
            self.scratch.recorded_revision = None;
            self.scratch.prepared = prepared;
            return;
        }

        if !prepared.is_empty() {
            let revision = self.scratch.prepared_revision;
            // Only this adapter sees the camera implementation. All recorded
            // pass groups below share one native surface and load state.
            let native_target = crate::resources::texture::ColourSurface::from_cached_views(
                target.main_texture(),
                target.main_texture_view(),
                target.main_texture_srgb_view(),
                target
                    .sampled_main_texture_view()
                    .zip(target.sampled_main_texture_srgb_view()),
                target.get_color_attachment().ops,
            );
            let target = &native_target;
            let Some(effect_depth) = self.floatz.effect_view().cloned() else {
                return;
            };
            let camera_views = bindings.camera_scene.view_bind_groups();
            let colour_input = ColourPassInputs {
                effect_depth: &effect_depth,
                device: bindings.device.wgpu_device(),
                depth,
                viewport: extracted_view.viewport.as_vec4().to_array(),
                geometry: geometry::record_geometry(&source.geometry, skinned),
                indirect_args: self.indirect.buffer(),
                compacted: None,
                registry: &bindings.registry,
                views: &camera_views,
                portal_level: None,
                exit_clip: None,
                scissor: None,
            };
            let table_layout = bindings.texture_layout();
            let table_binds =
                self.texture_table
                    .scene_binds(&bindings.device, &bindings.registry, table_layout);

            let diagnostics = context.diagnostic_recorder();
            let diagnostics = diagnostics.as_deref();
            let encoder = context.command_encoder();
            let gpu_span = diagnostics.time_span(encoder, GPU_SPAN_COLOUR);
            self.floatz.clear_effect_depth(encoder);
            let mut resolve_failures = 0u32;
            let mut resolve = |encoder: &mut wgpu::CommandEncoder| {
                if needs_floatz {
                    let span = diagnostics
                        .time_span(encoder, crate::diag::render_frame_diag::GPU_SPAN_FLOATZ);
                    let ready = floatz::resolve_depth(encoder, &self.floatz);
                    span.end(encoder);
                    if !ready {
                        resolve_failures += 1;
                        return false;
                    }
                    self.floatz.resolved_frame = Some(products.0.frame_id);
                }
                if needs_resolved_scene {
                    self.resolved_scene.copy(encoder, target.main_texture());
                }
                true
            };
            let compacted = if let (Some(args), Some(clip)) = (self.indirect.buffer(), cull_clip) {
                self.compact
                    .dispatch(
                        &prepared,
                        revision,
                        distinct_srgb,
                        args,
                        clip,
                        &bindings.device,
                        &bindings.queue,
                        encoder,
                    )
                    .then(|| self.compact.view())
                    .flatten()
            } else {
                None
            };
            let colour_input = ColourPassInputs {
                compacted,
                ..colour_input
            };
            let output = super::portal_scene::PortalScene {
                input: &colour_input,
                target,
                binds: table_binds,
                draws: &prepared,
                retained_runs: &self.scratch.retained_pass_runs,
                retained_revision: (!first_record).then_some(revision),
                samples: view.msaa.samples(),
                diagnostics,
            }
            .record(encoder, exec_frame, &mut resolve);
            if needs_floatz {
                let span =
                    diagnostics.time_span(encoder, crate::diag::render_frame_diag::GPU_SPAN_FLOATZ);
                if floatz::resolve_depth(encoder, &self.floatz) {
                    self.floatz.resolved_frame = Some(products.0.frame_id);
                } else {
                    resolve_failures += 1;
                }
                span.end(encoder);
            }
            gpu_span.end(encoder);
            if resolve_failures > 0 {
                refused_draws = refused_draws.saturating_add(resolve_failures);
            }
            refused_draws = refused_draws.saturating_add(output.refused_draws);
            if output.encode_not_ready > 0 {
                pipeline_not_ready = pipeline_not_ready.saturating_add(output.encode_not_ready);
            }
        }
        *accounting.working_set = crate::ColourWorkingSet {
            hits: ready_draws.saturating_add(refused_draws),
            pipeline_not_ready,
            smodel_index: source
                .geometry
                .static_identity
                .world_products
                .0
                .zip(source.geometry.smodel_index.as_ref())
                .map(
                    |(owner, buffer)| super::super::gpu_resources::SmodelIndexResidency {
                        owner,
                        revision: source.geometry.static_epoch,
                        words: buffer.size() / std::mem::size_of::<u32>() as u64,
                    },
                ),
        };

        self.scratch.prepared = prepared;
    }
}

pub(super) fn draw_exact_colour(
    shared: &mut super::super::NativeRenderShared,
    state: &mut super::ColourState,
    view: &FrameCamera,
    context: &mut RenderContext,
    gpu: &crate::contracts::device::NativeGpuHandles,
) {
    let source = ColourFrameSource {
        frame: &shared.frame,
        support: &shared.skin_support,
        skin_failure: &shared.skin_failure,
        geometry: &state.geometry,
    };
    let bindings = ColourPassBindings {
        pipeline: &state.pipeline,
        registry: &state.registry,
        device: &gpu.device,
        queue: &gpu.queue,
        binding_cache: &state.binding_cache,
        camera_scene: &state.camera_scene,
    };
    let shadow = ColourShadowRecorder {
        shadow_binding: &state.shadow_binding,
        shadow_scene: &state.shadow_scene,
        static_draws: &state.static_draws,
        shadow_scratch: &mut state.shadow_scratch,
        shadow_table: &mut state.shadow_table,
    };
    let accounting = ColourSubmitAccounting {
        working_set: &mut shared.working_set,
    };
    let recorder = ColourPassRecorder {
        cam: &mut state.cam,
        scratch: &mut state.scratch,
        indirect: &mut state.indirect,
        gpu_cull: &mut state.gpu_cull,
        compact: &mut state.compact,
        floatz: shared.floatz.as_mut().expect("native depth resolve"),
        resolved_scene: &state.resolved_scene,
        texture_table: &mut state.texture_table,
    };
    recorder.record(view, source, bindings, shadow, accounting, context);
}
