use super::encode::{ColourPassInputs, RecordMesh};
use super::*;
use render_frame::native_camera::FrameCamera;

pub(super) struct ColourFrameSource<'w> {
    frame: &'w PublishedRenderFrame,
    support: &'w crate::SkinSupport,
    skin_failure: &'w render_frame::SkinFailure,
    geometry: &'w ExactColourGeometry,
}

pub(super) struct ColourPassBindings<'w> {
    pipeline: &'w ExactColourPipeline,
    registry: &'w ExactPipelineRegistry,
    device: &'w NativeDevice,
    queue: &'w NativeQueue,
    adapter: &'w render_frame::NativeAdapter,
    binding_cache: &'w ExactColourBindingCache,
    constant_arena: &'w ExactConstantArena,
}

pub(super) struct ColourShadowRecorder<'w> {
    shadow_binding: &'w ExactShadowBindingCache,
    shadow_arena: &'w ShadowmapSunArena,
    spot_arena: &'w ShadowmapSpotArena,
    static_draws: &'w ResidentShadowStaticDraws,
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
    hiz: &'w mut super::hiz::HiZCuller,
    floatz: &'w mut ExactFloatZResolve,
    resolved_scene: &'w super::super::resolved_scene::ResolvedScene,
    texture_table: &'w mut SceneTextureTables,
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
    fn texture_layout(&self) -> &gpu_core::pipeline::BindingLayout {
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
            &bindings.queue,
            &self.shadow_arena,
            &self.spot_arena,
            &self.static_draws,
        )
    }
}

impl ColourPassRecorder<'_> {
    fn record(
        self,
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
            && bindings.constant_arena.generation == extracted.world.generation
            && shadow.shadow_table.epoch() == shadow_epoch
            && self
                .texture_table
                .0
                .iter()
                .all(|table| table.epoch() == scene_epoch);
        if !table_epoch_ok {
            diag::error!(
                World,
                "drawsurf colour submit: prepared work is from another table epoch (extracted={:?} binding_cache={:?} shadow_binding={:?} arena={:?} prepared_scene={scene_epoch:?} prepared_shadow={shadow_epoch:?} scene={:?} shadow={:?}) — prepare did not run before record; refusing to record against a table this frame never numbered",
                extracted.world.generation,
                bindings.binding_cache.generation,
                shadow.shadow_binding.generation,
                bindings.constant_arena.generation,
                self.texture_table
                    .0
                    .each_ref()
                    .map(ExactTextureTable::epoch),
                shadow.shadow_table.epoch(),
            );
            return;
        }
        let colour = products.0.product(FrameProductKind::Colour);
        let light = products.0.product(FrameProductKind::Light);
        let emissive = products.0.product(FrameProductKind::Emissive);
        let tess = self
            .scratch
            .upload_skinned(&bindings.device, &bindings.queue);
        let smodel_skinned_vertex = tess.vertex.as_ref();
        let smodel_skinned_index = tess.index.as_ref();
        let smodel_skinned_vertex_lighting = tess.lighting.as_ref();
        let shadow_prepare::ShadowSubmitResult {
            sun: sun_submit,
            spot: spot_submit,
            ..
        } = shadow.record(&bindings, &source.geometry, context);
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
        if colour.ordered_draws.is_empty()
            && light.ordered_draws.is_empty()
            && emissive.ordered_draws.is_empty()
        {
            return;
        }
        let (Some(target), Some(depth)) = (view.target.as_ref(), view.depth.as_ref()) else {
            return;
        };
        let extracted_view = &view.view;
        if !self.cam.active {
            return;
        }
        let ready_draws = self.cam.ready_draws;
        let mut refused_draws = self.cam.refused_draws;
        let mut pipeline_not_ready = self.cam.pipeline_not_ready;
        let needs_floatz = self.cam.needs_floatz;
        let needs_resolved_scene = self.cam.needs_resolved_scene;
        let mut prepared = std::mem::take(&mut self.scratch.prepared);

        let sun_shadow_produced = sun_submit.gpu != 0;
        let spot_shadow_produced = spot_submit.slots != 0 || spot_submit.gpu != 0;
        let first_record = self.scratch.recorded_revision != Some(self.scratch.prepared_revision);
        let deps = if first_record {
            super::ShadowProductDependencies::NONE
        } else {
            self.scratch.recorded_dependencies
        };
        let may_filter = (!sun_shadow_produced && (first_record || deps.sun))
            || (!spot_shadow_produced && (first_record || deps.spot));
        if may_filter {
            let held = retain_camera_draws_with_sun_content(
                &mut prepared, sun_shadow_produced, spot_shadow_produced,
            );
            if held > 0 {
                refused_draws = refused_draws.saturating_add(held);
                self.scratch.invalidate_filtered_camera();
            }
        }

        if !prepared.is_empty() {
            let revision = self.scratch.prepared_revision;
            if self.scratch.recorded_revision != Some(revision) {
                coalesce_exact_draws(&mut prepared);
                if extracted.frame.exec_frame.portal.is_none() {
                    self.scratch.retained_pass_runs.rebuild(&prepared);
                }
                let mut deps = super::ShadowProductDependencies::NONE;
                for draw in &prepared {
                    deps.merge(draw.shadow_dependencies);
                }
                self.scratch.recorded_dependencies = deps;
                self.scratch.recorded_revision = Some(revision);
            }
            // Portal camera rows are already admitted in their own unfolded
            // spaces; the root camera frustum cannot cull those rows.
            let cull_clip = extracted.frame.exec_frame.clip_from_world.filter(|_| {
                extracted.frame.exec_frame.portal.is_none()
                    && super::gpu_cull::gpu_cull_enabled()
            });
            let hiz_split = cull_clip.and_then(|_| super::hiz::split(&prepared));
            if hiz_split.is_some() { self.gpu_cull.invalidate_visibility(); }
            self.indirect.publish(
                &mut prepared,
                revision,
                cull_clip.is_none(),
                &bindings.device,
                &bindings.adapter,
                &bindings.queue,
            );
            if let (Some(indirect_buf), Some(clip_from_world)) = (
                self.indirect.buffer(),
                cull_clip,
            ) {
                self.gpu_cull.dispatch(
                    &prepared,
                    revision,
                    indirect_buf,
                    clip_from_world,
                    &bindings.device,
                    &bindings.queue,
                    context.command_encoder(),
                );
            } else {
                self.gpu_cull.invalidate_visibility();
            }
            let exec_frame = &extracted.frame.exec_frame;
            // Only this adapter sees the camera implementation. All recorded
            // pass groups below share one native surface and load state.
            let native_target = gpu_core::texture::ColourSurface::from_cached_views(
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
            let colour_input = ColourPassInputs {
                effect_depth: &effect_depth,
                device: bindings.device.wgpu_device(),
                depth,
                viewport: extracted_view.viewport.as_vec4().to_array(),
                geometry: geometry::record_geometry(
                    &source.geometry,
                    RecordMesh {
                        vertex: smodel_skinned_vertex,
                        lighting: smodel_skinned_vertex_lighting,
                        index: smodel_skinned_index,
                    },
                ),
                indirect_args: self.indirect.buffer(),
                compacted: None,
                registry: &bindings.registry,
                constants: bindings
                    .constant_arena
                    .gpu
                    .each_ref()
                    .map(|arena| arena.bind_group.as_ref()),
                portal_level: None,
                exit_clip: None,
                scissor: None,
            };
            let table_layout = bindings.texture_layout();
            let table_binds = self.texture_table.0.each_mut().map(|table| {
                &table
                    .binds(&bindings.device, &bindings.registry, table_layout)
                    .scene
            });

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
            let output = if let (Some(split), Some(clip), Some(args)) =
                (hiz_split, cull_clip, self.indirect.buffer())
            {
                let run = &self.scratch.retained_pass_runs;
                let early_binds = [table_binds[0], table_binds[1]];
                let mut out = run.record_range(false, None, &colour_input, encoder, target,
                    early_binds, &prepared, "hiz first pass", 0..split);
                let viewport = colour_input.viewport;
                self.hiz.dispatch(&prepared, revision, split, clip, viewport, depth,
                    args, &bindings.device, &bindings.queue, encoder);
                self.compact.invalidate();
                let compacted = self.compact.dispatch(&prepared, revision, args, clip,
                    &bindings.device, &bindings.queue, encoder).then(|| self.compact.view()).flatten();
                let suffix = ColourPassInputs { compacted, ..colour_input };
                out.add(run.record_range(false, None, &suffix, encoder, target,
                    early_binds, &prepared, "hiz second pass", split..usize::MAX));
                if run.has_late() && resolve(encoder) {
                    out.add(run.record(true, None, &suffix, encoder, target,
                        [table_binds[2], table_binds[3]], &prepared, "portal view late"));
                }
                out
            } else {
                let compacted = if let (Some(args), Some(clip)) = (self.indirect.buffer(), cull_clip) {
                    self.compact.dispatch(&prepared, revision, args, clip,
                        &bindings.device, &bindings.queue, encoder).then(|| self.compact.view()).flatten()
                } else { None };
                let colour_input = ColourPassInputs { compacted, ..colour_input };
                super::portal_scene::PortalScene {
                    input: &colour_input,
                    target,
                    binds: table_binds,
                    draws: &prepared,
                    retained_runs: &self.scratch.retained_pass_runs,
                    retained_revision: (!first_record).then_some(revision),
                    samples: view.msaa.samples(),
                    diagnostics,
                }.record(encoder, exec_frame, &mut resolve)
            };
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
        };

        self.scratch.prepared = prepared;
    }
}

pub(super) fn draw_exact_colour(
    shared: &mut super::super::NativeRenderShared,
    state: &mut super::ColourState,
    view: &FrameCamera,
    context: &mut RenderContext,
    gpu: &render_frame::device::NativeGpuHandles,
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
        adapter: &gpu.adapter,
        binding_cache: &state.binding_cache,
        constant_arena: &state.constant_arena,
    };
    let shadow = ColourShadowRecorder {
        shadow_binding: &state.shadow_binding,
        shadow_arena: &state.shadow_arena,
        spot_arena: &state.spot_arena,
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
        hiz: &mut state.hiz,
        floatz: shared.floatz.as_mut().expect("native depth resolve"),
        resolved_scene: &state.resolved_scene,
        texture_table: &mut state.texture_table,
    };
    recorder.record(view, source, bindings, shadow, accounting, context);
}
