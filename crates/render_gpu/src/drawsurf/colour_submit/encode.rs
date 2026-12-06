use super::{ExactTessBind, GpuSubmitRefusal, PreparedExactDraw, bsp_kind_index, indirect};
use crate::drawsurf::exact_pipeline::ExactPipelineRegistry;
use crate::drawsurf::floatz::EFFECT_DEPTH_FORMAT;
use crate::drawsurf::scene_depth::{SCENE_DEPTH_FORMAT, SceneDepthTexture};
use gpu_core::texture::ColourSurface;
use std::collections::HashMap;
use std::time::Instant;
use wgpu::{BindGroup, Buffer};
use wgpu::{
    CommandEncoder, IndexFormat, LoadOp, RenderBundle, RenderBundleDepthStencil,
    RenderBundleDescriptor, RenderBundleEncoderDescriptor, RenderPassColorAttachment,
    RenderPassDescriptor, StoreOp, TextureFormat,
};

struct CachedColourBundle {
    bundle: RenderBundle,
    indexed: u32,
    bsp_drawn_surfaces: [u32; 4],
    bindings: RecordCensus,
    depth_range: (f32, f32),
}

#[derive(Default)]
pub(crate) struct ColourRenderBundleCache {
    epoch: u64,
    last_miss: Option<u64>,
    entries: HashMap<u64, CachedColourBundle>,
}

impl ColourRenderBundleCache {
    const MAX_ENTRIES: usize = 16;

    fn reset_if_epoch_changed(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.entries.clear();
            self.last_miss = None;
            self.epoch = epoch;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct RecordCensus {
    pub(super) group0: u32,
    pub(super) group1: u32,

    pub(super) state: u32,

    pub(super) multi_draws: u32,
    pub(super) multi_draw_commands: u32,
}

impl RecordCensus {
    pub(super) fn total(self) -> u32 {
        self.group0.saturating_add(self.group1)
    }

    pub(super) fn add(&mut self, other: Self) {
        self.group0 = self.group0.saturating_add(other.group0);
        self.group1 = self.group1.saturating_add(other.group1);
        self.state = self.state.saturating_add(other.state);
        self.multi_draws = self.multi_draws.saturating_add(other.multi_draws);
        self.multi_draw_commands = self
            .multi_draw_commands
            .saturating_add(other.multi_draw_commands);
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
    pub(super) cached: RecordMesh<'a>,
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
            ExactTessBind::SmodelCached => self.cached,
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
    pub(super) registry: &'a ExactPipelineRegistry,
    pub(super) constants: [Option<&'a BindGroup>; super::COLOUR_PREPARE_LANES],
    pub(super) focused_object_id: Option<u16>,
}

#[derive(Default)]
pub(super) struct ColourRecordResult {
    pub(super) indexed: u32,
    pub(super) drop_ms: f32,
    pub(super) bsp_drawn_surfaces: [u32; 4],
    pub(super) bsp_draw_refused_surfaces: [u32; 4],
    pub(super) focused_drawn: u32,
    pub(super) bindings: RecordCensus,
    pub(super) refused_draws: u32,
    pub(super) encode_not_ready: u32,
    pub(super) last_refusal: Option<GpuSubmitRefusal>,
}

impl ColourRecordResult {
    pub(super) fn add(&mut self, run: Self) {
        self.indexed = self.indexed.saturating_add(run.indexed);
        self.drop_ms += run.drop_ms;
        self.focused_drawn = self.focused_drawn.saturating_add(run.focused_drawn);
        self.bindings.add(run.bindings);
        self.refused_draws = self.refused_draws.saturating_add(run.refused_draws);
        self.encode_not_ready = self.encode_not_ready.saturating_add(run.encode_not_ready);
        self.last_refusal = run.last_refusal.or(self.last_refusal.take());
        for lane in 0..3 {
            self.bsp_drawn_surfaces[lane] =
                self.bsp_drawn_surfaces[lane].saturating_add(run.bsp_drawn_surfaces[lane]);
            self.bsp_draw_refused_surfaces[lane] = self.bsp_draw_refused_surfaces[lane]
                .saturating_add(run.bsp_draw_refused_surfaces[lane]);
        }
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
        let run = record_colour_run(
            input,
            encoder,
            attachment,
            color_format,
            textures_bind[usize::from(srgb_write)],
            std::iter::from_fn(|| {
                draws.next_if(|draw| draw.state.srgb_write_enable() == srgb_write)
            }),
            label,
        );
        result.add(run);
    }
    result
}

fn record_colour_run<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    attachment: RenderPassColorAttachment<'_>,
    color_format: TextureFormat,
    textures_bind: &BindGroup,
    draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    label: &'static str,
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

    // Fast path: when a steady draw run repeats across frames (same buffers,
    // pipelines, bind groups, and constant depth range), replay a pre-recorded
    // `wgpu::RenderBundle` via `execute_bundles` in one call.
    let draw_vec: Vec<&'a PreparedExactDraw> = draws.into_iter().collect();
    if input.portal_level.is_none()
        && input.focused_object_id.is_none()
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
            result.bsp_drawn_surfaces = entry.bsp_drawn_surfaces;
            result.bindings = entry.bindings;
            let drop_started = Instant::now();
            drop(pass);
            result.drop_ms = drop_started.elapsed().as_secs_f32() * 1000.0;
            return result;
        }
        if cache.last_miss == Some(fingerprint) {
            if let Some(entry) =
                build_colour_bundle(input, color_format, textures_bind, &draw_vec, depth_range)
            {
                if cache.entries.len() >= ColourRenderBundleCache::MAX_ENTRIES {
                    cache.entries.clear();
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
                result.bsp_drawn_surfaces = entry.bsp_drawn_surfaces;
                result.bindings = entry.bindings;
                cache.entries.insert(fingerprint, entry);
                cache.last_miss = None;
                let drop_started = Instant::now();
                drop(pass);
                result.drop_ms = drop_started.elapsed().as_secs_f32() * 1000.0;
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
                issue_indirect(&mut pass, indirect_args, done, &mut result.bindings);
            }
        };
    }

    for draw in draws {
        let Some(gpu_pipeline) = input.registry.ready(draw.pipeline) else {
            result.refused_draws = result.refused_draws.saturating_add(1);
            result.encode_not_ready = result.encode_not_ready.saturating_add(1);
            result.last_refusal = Some(GpuSubmitRefusal::PipelineNotReady);
            if draw.bsp_counted
                && let Some(kind) = draw.bsp_kind
            {
                let lane = bsp_kind_index(kind);
                result.bsp_draw_refused_surfaces[lane] = result.bsp_draw_refused_surfaces[lane]
                    .saturating_add(u32::from(draw.bsp_surf_count));
            }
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
            result.last_refusal = Some(GpuSubmitRefusal::ConstantArenaMissing);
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
            result.last_refusal = Some(GpuSubmitRefusal::UnsupportedTessKind);
            if draw.bsp_counted
                && let Some(kind) = draw.bsp_kind
            {
                let lane = bsp_kind_index(kind);
                result.bsp_draw_refused_surfaces[lane] = result.bsp_draw_refused_surfaces[lane]
                    .saturating_add(u32::from(draw.bsp_surf_count));
            }
            continue;
        };
        if bound_pipeline != Some(draw.pipeline) {
            issue_indirect_batch!();
            pass.set_pipeline(gpu_pipeline);
            result.bindings.state = result.bindings.state.saturating_add(1);
            bound_pipeline = Some(draw.pipeline);
        }
        let mesh_key = (
            draw.tess,
            std::ptr::from_ref(vertex),
            std::ptr::from_ref(index),
            mesh.lighting.map(std::ptr::from_ref),
            if draw.tess == ExactTessBind::SmodelCached {
                draw.smc_stream_off
            } else {
                0
            },
        );
        if bound_mesh != Some(mesh_key) {
            issue_indirect_batch!();
            let vertex_slice = if draw.tess == ExactTessBind::SmodelCached {
                let end = draw
                    .smc_stream_off
                    .saturating_add(u64::from(lighting_iw4::SMC_BANK_VB_BYTES));
                vertex.slice(draw.smc_stream_off..end)
            } else {
                vertex.slice(..)
            };
            pass.set_vertex_buffer(0, vertex_slice);
            if let Some(lighting) = mesh.lighting {
                pass.set_vertex_buffer(1, lighting.slice(..));
            }
            if draw.tess == ExactTessBind::World
                && let Some(effect) = input.geometry.world_effect
            {
                pass.set_vertex_buffer(2, effect.slice(..));
            }
            result.bindings.state = result.bindings.state.saturating_add(1);
            if draw.tess == ExactTessBind::World
                && let Some(layer) = input.geometry.world_layer
            {
                pass.set_vertex_buffer(1, layer.slice(..));
                result.bindings.state = result.bindings.state.saturating_add(1);
            }
            let index_format = if matches!(
                draw.tess,
                ExactTessBind::SmodelCached | ExactTessBind::MarkMesh
            ) {
                IndexFormat::Uint16
            } else {
                IndexFormat::Uint32
            };
            pass.set_index_buffer(index.slice(..), index_format);
            result.bindings.state = result.bindings.state.saturating_add(1);
            bound_mesh = Some(mesh_key);
        }
        if vp_w > 0.0 && vp_h > 0.0 && bound_depth != Some((draw.depth_min, draw.depth_max)) {
            issue_indirect_batch!();
            pass.set_viewport(vp_x, vp_y, vp_w, vp_h, draw.depth_min, draw.depth_max);
            result.bindings.state = result.bindings.state.saturating_add(1);
            bound_depth = Some((draw.depth_min, draw.depth_max));
        }

        if bound_arena != Some(draw.arena_lane) {
            issue_indirect_batch!();
            pass.set_bind_group(0, Some(constants_bind), &[]);
            bound_arena = Some(draw.arena_lane);
            result.bindings.group0 = result.bindings.group0.saturating_add(1);
        }
        if !textures_bound {
            pass.set_bind_group(1, Some(textures_bind), &[]);
            textures_bound = true;
            result.bindings.group1 = result.bindings.group1.saturating_add(1);
        }
        if draw.tess == ExactTessBind::World {
            let logical = input.geometry.world_index_count;
            let end = draw.start.saturating_add(draw.count);
            if end > logical {
                result.refused_draws = result.refused_draws.saturating_add(1);
                result.last_refusal = Some(GpuSubmitRefusal::WorldPretessSpanBeyondLimit {
                    start: draw.start,
                    count: draw.count,
                    logical_len: logical,
                    epoch: input.geometry.world_layout_epoch,
                });
                continue;
            }
        }
        match (indirect_args, draw.indirect_arg) {
            (Some(_), Some(slot)) => {
                if let Some(done) = batch.push(slot) {
                    issue_indirect(&mut pass, indirect_args, done, &mut result.bindings);
                }
            }
            _ => pass.draw_indexed(
                draw.start..draw.start.saturating_add(draw.count),
                0,
                constant_base..constant_base.saturating_add(1),
            ),
        }
        result.indexed = result.indexed.saturating_add(1);
        if draw.owner_object_id == input.focused_object_id && input.focused_object_id.is_some() {
            result.focused_drawn = result.focused_drawn.saturating_add(1);
        }
        if draw.bsp_counted
            && let Some(kind) = draw.bsp_kind
        {
            let lane = bsp_kind_index(kind);
            result.bsp_drawn_surfaces[lane] =
                result.bsp_drawn_surfaces[lane].saturating_add(u32::from(draw.bsp_surf_count));
        }
    }
    issue_indirect_batch!();
    let drop_started = Instant::now();
    drop(pass);
    result.drop_ms = drop_started.elapsed().as_secs_f32() * 1000.0;
    result
}

fn issue_indirect<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    args: Option<&'a wgpu::Buffer>,
    batch: indirect::IndirectBatch,
    record_n: &mut RecordCensus,
) {
    let Some(args) = args else {
        return;
    };
    pass.multi_draw_indexed_indirect(
        args,
        indirect::ExactIndirectDraws::byte_offset(batch.first()),
        batch.count(),
    );
    record_n.multi_draws = record_n.multi_draws.saturating_add(1);
    record_n.multi_draw_commands = record_n.multi_draw_commands.saturating_add(batch.count());
}

fn bundle_fingerprint(
    input: &ColourPassInputs<'_>,
    color_format: TextureFormat,
    textures_bind: &BindGroup,
    draws: &[&PreparedExactDraw],
) -> Option<(u64, (f32, f32))> {
    let first = draws.first()?;
    let depth_range = (first.depth_min, first.depth_max);
    let mut hash = asset_transport::fnv1a64(&(draws.len() as u64).to_le_bytes());
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&color_format, &mut hasher);
    hash = asset_transport::fnv1a64_more(hash, &std::hash::Hasher::finish(&hasher).to_le_bytes());
    hash = asset_transport::fnv1a64_more(hash, &input.depth.texture.sample_count().to_le_bytes());
    hash = asset_transport::fnv1a64_more(
        hash,
        &(std::ptr::from_ref(textures_bind) as usize).to_le_bytes(),
    );
    hash = asset_transport::fnv1a64_more(
        hash,
        &input
            .indirect_args
            .map_or(0usize, |buf| std::ptr::from_ref(buf) as usize)
            .to_le_bytes(),
    );
    for bg in &input.constants {
        hash = asset_transport::fnv1a64_more(
            hash,
            &bg.map_or(0usize, |b| std::ptr::from_ref(b) as usize)
                .to_le_bytes(),
        );
    }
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
        let (Some(vertex), Some(index)) = (mesh.vertex, mesh.index) else {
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
        hash = asset_transport::fnv1a64_more(hash, &draw.smc_stream_off.to_le_bytes());
        hash = asset_transport::fnv1a64_more(
            hash,
            &(std::ptr::from_ref(vertex) as usize).to_le_bytes(),
        );
        hash = asset_transport::fnv1a64_more(
            hash,
            &(std::ptr::from_ref(index) as usize).to_le_bytes(),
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
    let mut bindings = RecordCensus::default();
    let mut indexed = 0u32;
    let mut bsp_drawn_surfaces = [0u32; 4];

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
            bindings.state = bindings.state.saturating_add(1);
            bound_pipeline = Some(draw.pipeline);
        }
        let mesh_key = (
            draw.tess,
            std::ptr::from_ref(vertex),
            std::ptr::from_ref(index),
            mesh.lighting.map(std::ptr::from_ref),
            if draw.tess == ExactTessBind::SmodelCached {
                draw.smc_stream_off
            } else {
                0
            },
        );
        if bound_mesh != Some(mesh_key) {
            let vertex_slice = if draw.tess == ExactTessBind::SmodelCached {
                let end = draw
                    .smc_stream_off
                    .saturating_add(u64::from(lighting_iw4::SMC_BANK_VB_BYTES));
                vertex.slice(draw.smc_stream_off..end)
            } else {
                vertex.slice(..)
            };
            encoder.set_vertex_buffer(0, vertex_slice);
            if let Some(lighting) = mesh.lighting {
                encoder.set_vertex_buffer(1, lighting.slice(..));
            }
            if draw.tess == ExactTessBind::World
                && let Some(effect) = input.geometry.world_effect
            {
                encoder.set_vertex_buffer(2, effect.slice(..));
            }
            bindings.state = bindings.state.saturating_add(1);
            if draw.tess == ExactTessBind::World
                && let Some(layer) = input.geometry.world_layer
            {
                encoder.set_vertex_buffer(1, layer.slice(..));
                bindings.state = bindings.state.saturating_add(1);
            }
            let index_format = if matches!(
                draw.tess,
                ExactTessBind::SmodelCached | ExactTessBind::MarkMesh
            ) {
                IndexFormat::Uint16
            } else {
                IndexFormat::Uint32
            };
            encoder.set_index_buffer(index.slice(..), index_format);
            bindings.state = bindings.state.saturating_add(1);
            bound_mesh = Some(mesh_key);
        }
        if bound_arena != Some(draw.arena_lane) {
            encoder.set_bind_group(0, Some(constants_bind), &[]);
            bound_arena = Some(draw.arena_lane);
            bindings.group0 = bindings.group0.saturating_add(1);
        }
        if !textures_bound {
            encoder.set_bind_group(1, Some(textures_bind), &[]);
            textures_bound = true;
            bindings.group1 = bindings.group1.saturating_add(1);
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
        if draw.bsp_counted
            && let Some(kind) = draw.bsp_kind
        {
            let lane = bsp_kind_index(kind);
            bsp_drawn_surfaces[lane] =
                bsp_drawn_surfaces[lane].saturating_add(u32::from(draw.bsp_surf_count));
        }
    }
    let bundle = encoder.finish(&RenderBundleDescriptor {
        label: Some("iw4_exact_colour_bundle"),
    });
    Some(CachedColourBundle {
        bundle,
        indexed,
        bsp_drawn_surfaces,
        bindings,
        depth_range,
    })
}
