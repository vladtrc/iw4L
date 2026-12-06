use super::{ExactTessBind, PreparedExactDraw, indirect};
use crate::drawsurf::exact_pipeline::ExactPipelineRegistry;
use crate::drawsurf::floatz::EFFECT_DEPTH_FORMAT;
use crate::drawsurf::scene_depth::{SCENE_DEPTH_FORMAT, SceneDepthTexture};
use gpu_core::texture::ColourSurface;
use std::collections::HashMap;
use wgpu::{BindGroup, Buffer};
use wgpu::{
    CommandEncoder, IndexFormat, LoadOp, RenderBundle, RenderBundleDepthStencil,
    RenderBundleDescriptor, RenderBundleEncoderDescriptor, RenderPassColorAttachment,
    RenderPassDescriptor, StoreOp, TextureFormat,
};

struct CachedColourBundle {
    bundle: RenderBundle,
    indexed: u32,
    depth_range: (f32, f32),
}

#[derive(Default)]
pub(crate) struct ColourRenderBundleCache {
    epoch: u64,
    last_miss: Option<u64>,
    entries: HashMap<u64, CachedColourBundle>,
    retained: HashMap<u64, u64>,
    retained_revision: Option<u64>,
}

impl ColourRenderBundleCache {
    const MAX_ENTRIES: usize = 16;

    fn reset_if_epoch_changed(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.entries.clear();
            self.retained.clear();
            self.retained_revision = None;
            self.last_miss = None;
            self.epoch = epoch;
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct RecordMesh<'a> {
    pub(super) vertex: Option<&'a Buffer>,
    pub(super) index: Option<&'a Buffer>,
    pub(super) lighting: Option<&'a Buffer>,
}

#[derive(Clone, Copy)]
pub(super) struct RecordGeometry<'a> {
    pub(super) world: RecordMesh<'a>,
    pub(super) smodel: RecordMesh<'a>,
    pub(super) skinned: RecordMesh<'a>,
    pub(super) xmodel: RecordMesh<'a>,
    pub(super) code: RecordMesh<'a>,
    pub(super) particles: RecordMesh<'a>,
    pub(super) marks: RecordMesh<'a>,
    pub(super) glass: RecordMesh<'a>,
    pub(super) world_layer: Option<&'a Buffer>,
    pub(super) world_effect: Option<&'a Buffer>,
    pub(super) world_index_count: u32,
    pub(super) world_layout_epoch: u64,
}

impl<'a> RecordGeometry<'a> {
    fn mesh(&self, tess: ExactTessBind) -> RecordMesh<'a> {
        match tess {
            ExactTessBind::World => self.world,
            ExactTessBind::Smodel => self.smodel,
            ExactTessBind::SmodelSkinned => self.skinned,
            ExactTessBind::XModel => self.xmodel,
            ExactTessBind::CodeMesh => self.code,
            ExactTessBind::ParticleCloud => self.particles,
            ExactTessBind::MarkMesh => self.marks,
            ExactTessBind::Glass => self.glass,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ColourPassInputs<'a> {
    pub(super) device: &'a wgpu::Device,
    pub(super) depth: &'a SceneDepthTexture,
    pub(super) effect_depth: &'a wgpu::TextureView,
    pub(super) viewport: [f32; 4],
    pub(super) portal_level: Option<u8>,
    pub(super) exit_clip: Option<&'a BindGroup>,
    pub(super) scissor: Option<[u32; 4]>,
    pub(super) geometry: RecordGeometry<'a>,
    pub(super) indirect_args: Option<&'a wgpu::Buffer>,
    pub(super) compacted: Option<super::indirect_compact::CompactedIndirect<'a>>,
    pub(super) registry: &'a ExactPipelineRegistry,
    pub(super) constants: [Option<&'a BindGroup>; super::COLOUR_PREPARE_LANES],
}

#[derive(Default)]
pub(super) struct ColourRecordResult {
    pub(super) indexed: u32,
    pub(super) refused_draws: u32,
    pub(super) encode_not_ready: u32,
}

impl ColourRecordResult {
    pub(super) fn add(&mut self, run: Self) {
        self.indexed = self.indexed.saturating_add(run.indexed);
        self.refused_draws = self.refused_draws.saturating_add(run.refused_draws);
        self.encode_not_ready = self.encode_not_ready.saturating_add(run.encode_not_ready);
    }
}

#[derive(Default)]
pub(super) struct RetainedPassRuns {
    phases: [Vec<RetainedPassRun>; 2],
}

struct RetainedPassRun {
    srgb: bool,
    rows: Vec<usize>,
}

impl RetainedPassRuns {
    pub(super) fn rebuild(&mut self, draws: &[PreparedExactDraw]) {
        self.rebuild_rows(draws.iter().map(|draw| (draw.after_scene_resolve, draw.state.srgb_write_enable())));
    }

    fn rebuild_rows(&mut self, rows: impl IntoIterator<Item = (bool, bool)>) {
        self.phases.iter_mut().for_each(Vec::clear);
        for (row, (late, srgb)) in rows.into_iter().enumerate() {
            let runs = &mut self.phases[usize::from(late)];
            if let Some(last) = runs.last_mut() && last.srgb == srgb {
                last.rows.push(row);
            } else {
                runs.push(RetainedPassRun { srgb, rows: vec![row] });
            }
        }
    }

    pub(super) fn has_late(&self) -> bool { !self.phases[1].is_empty() }

    pub(super) fn record(
        &self,
        late: bool,
        revision: Option<u64>,
        input: &ColourPassInputs<'_>,
        encoder: &mut CommandEncoder,
        target: &ColourSurface<'_>,
        binds: [&BindGroup; 2],
        draws: &[PreparedExactDraw],
        label: &'static str,
    ) -> ColourRecordResult {
        self.record_range(late, revision, input, encoder, target, binds, draws, label, 0..usize::MAX)
    }

    pub(super) fn record_range(
        &self, late: bool, revision: Option<u64>, input: &ColourPassInputs<'_>,
        encoder: &mut CommandEncoder, target: &ColourSurface<'_>, binds: [&BindGroup; 2],
        draws: &[PreparedExactDraw], label: &'static str, range: std::ops::Range<usize>,
    ) -> ColourRecordResult {
        let mut result = ColourRecordResult::default();
        for (group, run) in self.phases[usize::from(late)].iter().enumerate() {
            let mut rows = run.rows.iter().copied().filter(|row| range.contains(row)).peekable();
            if rows.peek().is_none() { continue; }
            let identity = revision.map(|revision| (revision, late, group));
            result.add(record_colour_group(input, encoder, target, binds, run.srgb,
                rows.map(|row| &draws[row]), label, identity));
        }
        result
    }
}

pub(super) fn record_colour_pass<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    target: &ColourSurface<'_>,
    textures_bind: [&BindGroup; 2],
    draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    label: &'static str,
) -> ColourRecordResult {
    let mut draws = draws.into_iter().peekable();
    if draws.peek().is_none() {
        return ColourRecordResult::default();
    }
    let mut result = ColourRecordResult::default();
    while let Some(first) = draws.peek() {
        let srgb_write = first.state.srgb_write_enable();
        result.add(record_colour_group(
            input, encoder, target, textures_bind, srgb_write,
            std::iter::from_fn(|| draws.next_if(|draw| draw.state.srgb_write_enable() == srgb_write)),
            label, None,
        ));
    }
    result
}

fn record_colour_group<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    target: &ColourSurface<'_>,
    textures_bind: [&BindGroup; 2],
    srgb_write: bool,
    draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    label: &'static str,
    retained: Option<(u64, bool, usize)>,
) -> ColourRecordResult {
    let mut ops = target.next_ops();
    if srgb_write && matches!(ops.load, LoadOp::Clear(_)) {
        let (view, resolve_target) = target.attachment_views(false);
        let clear_attachments = [Some(RenderPassColorAttachment {
            view,
            resolve_target,
            ops,
            depth_slice: None,
        })];
        let clear_pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("iw4_exact_colour_raw_clear"),
            color_attachments: &clear_attachments,
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        drop(clear_pass);
        ops.load = LoadOp::Load;
    }
    let (view, resolve_target) = target.attachment_views(srgb_write);
    let attachment = RenderPassColorAttachment {
        view,
        resolve_target,
        ops,
        depth_slice: None,
    };
    let color_format = if srgb_write {
        target.main_texture_format().add_srgb_suffix()
    } else {
        target.main_texture_format()
    };
    record_colour_run(input, encoder, attachment, color_format,
        textures_bind[usize::from(srgb_write)], draws, label, retained)
}

fn record_colour_run<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    attachment: RenderPassColorAttachment<'_>,
    color_format: TextureFormat,
    textures_bind: &BindGroup,
    draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    label: &'static str,
    retained: Option<(u64, bool, usize)>,
) -> ColourRecordResult {
    let mut result = ColourRecordResult::default();
    let attachments = [
        Some(attachment),
        Some(RenderPassColorAttachment {
            view: input.effect_depth,
            resolve_target: None,
            ops: wgpu::Operations {
                load: LoadOp::Load,
                store: StoreOp::Store,
            },
            depth_slice: None,
        }),
    ];
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &attachments,
        depth_stencil_attachment: Some(input.depth.get_attachment(StoreOp::Store)),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let Some([x, y, w, h]) = input.scissor {
        pass.set_scissor_rect(x, y, w, h);
    }
    let mut bound_exit_clip = None;
    if let Some(level) = input.portal_level {
        pass.set_stencil_reference(u32::from(level) << 6);
    }
    let [vp_x, vp_y, vp_w, vp_h] = input.viewport;

    let retained_key = retained.filter(|_| input.compacted.is_none()).map(|identity| retained_bundle_key(input, color_format, textures_bind, identity));
    if let (Some(key), Some((revision, _, _))) = (retained_key, retained) {
        let mut cache = input.registry.render_bundles.lock().expect("colour render bundle cache");
        cache.reset_if_epoch_changed(input.geometry.world_layout_epoch);
        if cache.retained_revision != Some(revision) {
            cache.retained.clear();
            cache.retained_revision = Some(revision);
        }
        if let Some(entry) = cache.retained.get(&key).and_then(|hash| cache.entries.get(hash)) {
            if vp_w > 0.0 && vp_h > 0.0 {
                pass.set_viewport(vp_x, vp_y, vp_w, vp_h, entry.depth_range.0, entry.depth_range.1);
            }
            pass.execute_bundles(std::iter::once(&entry.bundle));
            result.indexed = entry.indexed;
            return result;
        }
    }
    // Fast path: when a steady draw run repeats across frames (same buffers,
    // pipelines, bind groups, and constant depth range), replay a pre-recorded
    // `wgpu::RenderBundle` via `execute_bundles` in one call.
    let draw_vec: Vec<&'a PreparedExactDraw> = draws.into_iter().collect();
    if input.compacted.is_none()
        && input.portal_level.is_none()
        && input.exit_clip.is_none()
        && draw_vec.len() >= 16
        && let Some((fingerprint, depth_range)) =
            bundle_fingerprint(input, color_format, textures_bind, &draw_vec)
    {
        let mut cache = input
            .registry
            .render_bundles
            .lock()
            .expect("colour render bundle cache");
        cache.reset_if_epoch_changed(input.geometry.world_layout_epoch);
        if let Some(entry) = cache.entries.get(&fingerprint) {
            if vp_w > 0.0 && vp_h > 0.0 {
                pass.set_viewport(
                    vp_x,
                    vp_y,
                    vp_w,
                    vp_h,
                    entry.depth_range.0,
                    entry.depth_range.1,
                );
            }
            pass.execute_bundles(std::iter::once(&entry.bundle));
            result.indexed = entry.indexed;
            drop(pass);
            if let Some(key) = retained_key { cache.retained.insert(key, fingerprint); }
            return result;
        }
        if retained_key.is_some() || cache.last_miss == Some(fingerprint) {
            if let Some(entry) =
                build_colour_bundle(input, color_format, textures_bind, &draw_vec, depth_range)
            {
                if cache.entries.len() >= ColourRenderBundleCache::MAX_ENTRIES {
                    cache.entries.clear();
                    cache.retained.clear();
                }
                if vp_w > 0.0 && vp_h > 0.0 {
                    pass.set_viewport(
                        vp_x,
                        vp_y,
                        vp_w,
                        vp_h,
                        entry.depth_range.0,
                        entry.depth_range.1,
                    );
                }
                pass.execute_bundles(std::iter::once(&entry.bundle));
                result.indexed = entry.indexed;
                cache.entries.insert(fingerprint, entry);
                if let Some(key) = retained_key { cache.retained.insert(key, fingerprint); }
                cache.last_miss = None;
                drop(pass);
                return result;
            }
        } else {
            cache.last_miss = Some(fingerprint);
        }
    }
    let draws = draw_vec;
    let mut bound_pipeline = None;
    let mut bound_mesh = None;
    let mut bound_depth = None;
    let mut bound_arena = None;
    let mut textures_bound = false;

    let indirect_args = input.indirect_args;
    let mut batch = indirect::IndirectBatch::default();

    macro_rules! issue_indirect_batch {
        () => {
            if let Some(done) = batch.take() {
                issue_indirect(&mut pass, indirect_args, input.compacted, done);
            }
        };
    }

    for draw in draws {
        let Some(gpu_pipeline) = input.registry.ready(draw.pipeline) else {
            result.refused_draws = result.refused_draws.saturating_add(1);
            result.encode_not_ready = result.encode_not_ready.saturating_add(1);
            continue;
        };
        if draw.count == 0 {
            continue;
        }
        let (Some(constant_base), Some(constants_bind)) = (
            draw.first_instance(),
            input
                .constants
                .get(usize::from(draw.arena_lane))
                .copied()
                .flatten(),
        ) else {
            result.refused_draws = result.refused_draws.saturating_add(1);
            continue;
        };
        let mesh = input.geometry.mesh(draw.tess);
        let clip = draw.slice_clip.as_deref().or(input.exit_clip);
        let clip_id = clip;
        if bound_exit_clip != clip_id {
            issue_indirect_batch!();
            if let Some(group) = clip {
                pass.set_bind_group(2, Some(group), &[]);
            }
            bound_exit_clip = clip_id;
        }
        let (vertex, index) = (mesh.vertex, mesh.index);
        let (Some(vertex), Some(index)) = (vertex, index) else {
            result.refused_draws = result.refused_draws.saturating_add(1);
            continue;
        };
        if bound_pipeline != Some(draw.pipeline) {
            issue_indirect_batch!();
            pass.set_pipeline(gpu_pipeline);
            bound_pipeline = Some(draw.pipeline);
        }
        let mesh_key = (
            draw.tess,
            std::ptr::from_ref(vertex),
            std::ptr::from_ref(index),
            mesh.lighting.map(std::ptr::from_ref),
        );
        if bound_mesh != Some(mesh_key) {
            issue_indirect_batch!();
            let vertex_slice = vertex.slice(..);
            pass.set_vertex_buffer(0, vertex_slice);
            if let Some(lighting) = mesh.lighting {
                pass.set_vertex_buffer(1, lighting.slice(..));
            }
            if draw.tess == ExactTessBind::World
                && let Some(effect) = input.geometry.world_effect
            {
                pass.set_vertex_buffer(2, effect.slice(..));
            }
            if draw.tess == ExactTessBind::World
                && let Some(layer) = input.geometry.world_layer
            {
                pass.set_vertex_buffer(1, layer.slice(..));
            }
            let index_format = if matches!(
                draw.tess,
                ExactTessBind::MarkMesh
            ) {
                IndexFormat::Uint16
            } else {
                IndexFormat::Uint32
            };
            pass.set_index_buffer(index.slice(..), index_format);
            bound_mesh = Some(mesh_key);
        }
        if vp_w > 0.0 && vp_h > 0.0 && bound_depth != Some((draw.depth_min, draw.depth_max)) {
            issue_indirect_batch!();
            pass.set_viewport(vp_x, vp_y, vp_w, vp_h, draw.depth_min, draw.depth_max);
            bound_depth = Some((draw.depth_min, draw.depth_max));
        }

        if bound_arena != Some(draw.arena_lane) {
            issue_indirect_batch!();
            pass.set_bind_group(0, Some(constants_bind), &[]);
            bound_arena = Some(draw.arena_lane);
        }
        if !textures_bound {
            pass.set_bind_group(1, Some(textures_bind), &[]);
            textures_bound = true;
        }
        if draw.tess == ExactTessBind::World {
            let logical = input.geometry.world_index_count;
            let end = draw.start.saturating_add(draw.count);
            if end > logical {
                result.refused_draws = result.refused_draws.saturating_add(1);
                continue;
            }
        }
        match (indirect_args, draw.indirect_arg) {
            (Some(_), Some(slot)) => {
                if let Some(done) = batch.push(slot) {
                    issue_indirect(&mut pass, indirect_args, input.compacted, done);
                }
            }
            _ => pass.draw_indexed(
                draw.start..draw.start.saturating_add(draw.count),
                0,
                constant_base..constant_base.saturating_add(1),
            ),
        }
        result.indexed = result.indexed.saturating_add(1);
    }
    issue_indirect_batch!();
    drop(pass);
    result
}

fn issue_indirect<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    args: Option<&'a wgpu::Buffer>,
    compacted: Option<super::indirect_compact::CompactedIndirect<'a>>,
    batch: indirect::IndirectBatch,
) {
    if compacted.is_some_and(|view| view.issue(pass, batch)) { return; }
    let Some(args) = args else {
        return;
    };
    pass.multi_draw_indexed_indirect(
        args,
        indirect::ExactIndirectDraws::byte_offset(batch.first()),
        batch.count(),
    );
}

fn retained_bundle_key(
    input: &ColourPassInputs<'_>,
    format: TextureFormat,
    textures: &BindGroup,
    identity: (u64, bool, usize),
) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    identity.hash(&mut hash);
    format.hash(&mut hash);
    input.depth.texture.sample_count().hash(&mut hash);
    textures.hash(&mut hash);
    input.indirect_args.hash(&mut hash);
    input.constants.hash(&mut hash);
    for kind in [ExactTessBind::World, ExactTessBind::Smodel, ExactTessBind::SmodelSkinned,
        ExactTessBind::XModel, ExactTessBind::CodeMesh, ExactTessBind::ParticleCloud,
        ExactTessBind::MarkMesh, ExactTessBind::Glass] {
        let mesh = input.geometry.mesh(kind);
        mesh.vertex.hash(&mut hash);
        mesh.index.hash(&mut hash);
        mesh.lighting.hash(&mut hash);
    }
    input.geometry.world_layer.hash(&mut hash);
    input.geometry.world_effect.hash(&mut hash);
    hash.finish()
}

fn bundle_fingerprint(
    input: &ColourPassInputs<'_>,
    color_format: TextureFormat,
    textures_bind: &BindGroup,
    draws: &[&PreparedExactDraw],
) -> Option<(u64, (f32, f32))> {
    let first = draws.first()?;
    let depth_range = (first.depth_min, first.depth_max);
    let mut hash = retained_bundle_key(input, color_format, textures_bind, (0, false, draws.len()));
    hash = asset_transport::fnv1a64_more(hash, &depth_range.0.to_bits().to_le_bytes());
    hash = asset_transport::fnv1a64_more(hash, &depth_range.1.to_bits().to_le_bytes());
    let logical_world = input.geometry.world_index_count;
    for draw in draws {
        if draw.count == 0
            || draw.slice_clip.is_some()
            || (draw.depth_min, draw.depth_max) != depth_range
            || input.registry.ready(draw.pipeline).is_none()
            || draw.first_instance().is_none()
        {
            return None;
        }
        if draw.tess == ExactTessBind::World
            && draw.start.saturating_add(draw.count) > logical_world
        {
            return None;
        }
        let mesh = input.geometry.mesh(draw.tess);
        let (Some(_), Some(_)) = (mesh.vertex, mesh.index) else {
            return None;
        };
        let Some(const_base) = draw.first_instance() else {
            return None;
        };
        hash = asset_transport::fnv1a64_more(hash, &draw.pipeline.index().to_le_bytes());
        hash = asset_transport::fnv1a64_more(hash, &(draw.tess as u8).to_le_bytes());
        hash = asset_transport::fnv1a64_more(hash, &draw.arena_lane.to_le_bytes());
        hash = asset_transport::fnv1a64_more(hash, &draw.start.to_le_bytes());
        hash = asset_transport::fnv1a64_more(hash, &draw.count.to_le_bytes());
        hash = asset_transport::fnv1a64_more(hash, &const_base.to_le_bytes());
        hash = asset_transport::fnv1a64_more(
            hash,
            &draw.indirect_arg.unwrap_or(u32::MAX).to_le_bytes(),
        );
    }
    Some((hash, depth_range))
}

fn build_colour_bundle(
    input: &ColourPassInputs<'_>,
    color_format: TextureFormat,
    textures_bind: &BindGroup,
    draws: &[&PreparedExactDraw],
    depth_range: (f32, f32),
) -> Option<CachedColourBundle> {
    let color_formats = [Some(color_format), Some(EFFECT_DEPTH_FORMAT)];
    let mut encoder = input
        .device
        .create_render_bundle_encoder(&RenderBundleEncoderDescriptor {
            label: Some("iw4_exact_colour_bundle"),
            color_formats: &color_formats,
            depth_stencil: Some(RenderBundleDepthStencil {
                format: SCENE_DEPTH_FORMAT,
                depth_read_only: false,
                stencil_read_only: false,
            }),
            sample_count: input.depth.texture.sample_count(),
            multiview: None,
        });
    let mut bound_pipeline = None;
    let mut bound_mesh = None;
    let mut bound_arena = None;
    let mut textures_bound = false;
    let mut indexed = 0u32;

    for draw in draws {
        let gpu_pipeline = input.registry.ready(draw.pipeline)?;
        let constant_base = draw.first_instance()?;
        let constants_bind = input
            .constants
            .get(usize::from(draw.arena_lane))
            .copied()
            .flatten()?;
        let mesh = input.geometry.mesh(draw.tess);
        let (Some(vertex), Some(index)) = (mesh.vertex, mesh.index) else {
            return None;
        };
        if bound_pipeline != Some(draw.pipeline) {
            encoder.set_pipeline(gpu_pipeline);
            bound_pipeline = Some(draw.pipeline);
        }
        let mesh_key = (
            draw.tess,
            std::ptr::from_ref(vertex),
            std::ptr::from_ref(index),
            mesh.lighting.map(std::ptr::from_ref),
        );
        if bound_mesh != Some(mesh_key) {
            let vertex_slice = vertex.slice(..);
            encoder.set_vertex_buffer(0, vertex_slice);
            if let Some(lighting) = mesh.lighting {
                encoder.set_vertex_buffer(1, lighting.slice(..));
            }
            if draw.tess == ExactTessBind::World
                && let Some(effect) = input.geometry.world_effect
            {
                encoder.set_vertex_buffer(2, effect.slice(..));
            }
            if draw.tess == ExactTessBind::World
                && let Some(layer) = input.geometry.world_layer
            {
                encoder.set_vertex_buffer(1, layer.slice(..));
            }
            let index_format = if matches!(
                draw.tess,
                ExactTessBind::MarkMesh
            ) {
                IndexFormat::Uint16
            } else {
                IndexFormat::Uint32
            };
            encoder.set_index_buffer(index.slice(..), index_format);
            bound_mesh = Some(mesh_key);
        }
        if bound_arena != Some(draw.arena_lane) {
            encoder.set_bind_group(0, Some(constants_bind), &[]);
            bound_arena = Some(draw.arena_lane);
        }
        if !textures_bound {
            encoder.set_bind_group(1, Some(textures_bind), &[]);
            textures_bound = true;
        }
        match (input.indirect_args, draw.indirect_arg) {
            (Some(args), Some(slot)) => {
                encoder
                    .draw_indexed_indirect(args, indirect::ExactIndirectDraws::byte_offset(slot));
            }
            _ => encoder.draw_indexed(
                draw.start..draw.start.saturating_add(draw.count),
                0,
                constant_base..constant_base.saturating_add(1),
            ),
        }
        indexed = indexed.saturating_add(1);
    }
    let bundle = encoder.finish(&RenderBundleDescriptor {
        label: Some("iw4_exact_colour_bundle"),
    });
    Some(CachedColourBundle {
        bundle,
        indexed,
        depth_range,
    })
}
