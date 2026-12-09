use super::{ExactTessBind, PreparedExactDraw, indirect};
use crate::drawsurf::exact_pipeline::ExactPipelineRegistry;
use crate::drawsurf::scene_depth::SceneDepthTexture;
use crate::resources::texture::ColourSurface;
use wgpu::{BindGroup, Buffer};
use wgpu::{
    CommandEncoder, IndexFormat, LoadOp, RenderPassColorAttachment, RenderPassDescriptor, StoreOp,
};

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
    pub(super) views: &'a [Option<&'a BindGroup>],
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
        self.rebuild_rows(
            draws
                .iter()
                .map(|draw| (draw.after_scene_resolve, draw.pass_srgb)),
        );
    }

    fn rebuild_rows(&mut self, rows: impl IntoIterator<Item = (bool, bool)>) {
        self.phases.iter_mut().for_each(Vec::clear);
        for (row, (late, srgb)) in rows.into_iter().enumerate() {
            let runs = &mut self.phases[usize::from(late)];
            if let Some(last) = runs.last_mut()
                && last.srgb == srgb
            {
                last.rows.push(row);
            } else {
                runs.push(RetainedPassRun {
                    srgb,
                    rows: vec![row],
                });
            }
        }
    }

    pub(super) fn has_late(&self) -> bool {
        !self.phases[1].is_empty()
    }

    pub(super) fn record(
        &self,
        late: bool,
        input: &ColourPassInputs<'_>,
        encoder: &mut CommandEncoder,
        target: &ColourSurface<'_>,
        binds: &[&BindGroup],
        draws: &[PreparedExactDraw],
        label: &'static str,
    ) -> ColourRecordResult {
        let mut result = ColourRecordResult::default();
        for run in &self.phases[usize::from(late)] {
            if run.rows.is_empty() {
                continue;
            }
            result.add(record_colour_group(
                input,
                encoder,
                target,
                binds,
                run.srgb,
                run.rows.iter().map(|&row| &draws[row]),
                label,
            ));
        }
        result
    }
}

pub(super) fn record_colour_pass<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    target: &ColourSurface<'_>,
    textures_bind: &[&BindGroup],
    draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    label: &'static str,
) -> ColourRecordResult {
    let mut draws = draws.into_iter().peekable();
    if draws.peek().is_none() {
        return ColourRecordResult::default();
    }
    let mut result = ColourRecordResult::default();
    while let Some(first) = draws.peek() {
        let srgb_write = first.pass_srgb;
        result.add(record_colour_group(
            input,
            encoder,
            target,
            textures_bind,
            srgb_write,
            std::iter::from_fn(|| draws.next_if(|draw| draw.pass_srgb == srgb_write)),
            label,
        ));
    }
    result
}

fn srgb_to_linear(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_clear_color(color: wgpu::Color) -> wgpu::Color {
    wgpu::Color {
        r: srgb_to_linear(color.r),
        g: srgb_to_linear(color.g),
        b: srgb_to_linear(color.b),
        a: color.a,
    }
}

fn record_colour_group<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    target: &ColourSurface<'_>,
    textures_bind: &[&BindGroup],
    srgb_write: bool,
    draws: impl IntoIterator<Item = &'a PreparedExactDraw>,
    label: &'static str,
) -> ColourRecordResult {
    let mut ops = target.next_ops();
    if srgb_write && let LoadOp::Clear(color) = ops.load {
        ops.load = LoadOp::Clear(linear_clear_color(color));
    }
    let (view, resolve_target) = target.attachment_views(srgb_write);
    let attachment = RenderPassColorAttachment {
        view,
        resolve_target,
        ops,
        depth_slice: None,
    };
    record_colour_run(input, encoder, attachment, textures_bind, draws, label)
}

fn record_colour_run<'a>(
    input: &ColourPassInputs<'_>,
    encoder: &mut CommandEncoder,
    attachment: RenderPassColorAttachment<'_>,
    textures_bind: &[&BindGroup],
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
    let mut bound_pipeline = None;
    let mut bound_mesh = None;
    let mut bound_depth = None;
    let mut bound_view = None;
    let mut bound_textures = None;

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
        let view_slot = draw.portal_tag;
        let (Some(_), Some(constants_bind)) = (
            draw.first_instance(),
            input
                .views
                .get(usize::from(view_slot))
                .copied()
                .flatten()
                .or_else(|| input.views.first().copied().flatten()),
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
            let index_format = if matches!(draw.tess, ExactTessBind::MarkMesh) {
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

        if bound_view != Some(view_slot) {
            issue_indirect_batch!();
            pass.set_bind_group(0, Some(constants_bind), &[]);
            bound_view = Some(view_slot);
        }
        let Some(textures_bind) = textures_bind.get(draw.texture_chunk as usize) else {
            result.refused_draws = result.refused_draws.saturating_add(1);
            continue;
        };
        if bound_textures != Some(draw.texture_chunk) {
            issue_indirect_batch!();
            pass.set_bind_group(1, Some(*textures_bind), &[]);
            bound_textures = Some(draw.texture_chunk);
        }
        if draw.tess == ExactTessBind::World {
            let logical = input.geometry.world_index_count;
            let end = draw.start.saturating_add(draw.count);
            if end > logical {
                result.refused_draws = result.refused_draws.saturating_add(1);
                continue;
            }
        }
        let (Some(_), Some(slot)) = (indirect_args, draw.indirect_arg) else {
            result.refused_draws = result.refused_draws.saturating_add(1);
            continue;
        };
        if let Some(done) = batch.push(slot) {
            issue_indirect(&mut pass, indirect_args, input.compacted, done);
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
    if compacted.is_some_and(|view| view.issue(pass, batch)) {
        return;
    }
    let Some(args) = args else {
        return;
    };
    pass.multi_draw_indexed_indirect(
        args,
        indirect::ExactIndirectDraws::byte_offset(batch.first()),
        batch.count(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawsurf::colour_submit::{
        exact_colour_target_format, scene_buffers::srgb_output_flags,
    };
    use crate::drawsurf::state::GfxPassState;
    use wgpu::TextureFormat;

    #[test]
    fn raw_clear_round_trips_every_unorm8_value() {
        for byte in 0..=255 {
            let c = f64::from(byte) / 255.0;
            let original = wgpu::Color {
                r: c,
                g: c,
                b: c,
                a: c,
            };
            let linear = linear_clear_color(original);
            assert_eq!(linear.a, original.a);
            for channel in [linear.r, linear.g, linear.b] {
                let encoded = if channel <= 0.0031308 {
                    channel * 12.92
                } else {
                    1.055 * channel.powf(1.0 / 2.4) - 0.055
                };
                assert_eq!((encoded * 255.0).round() as u8, byte);
            }
        }
    }

    #[test]
    fn retained_runs_coalesce_opaque_but_preserve_blended_attachment() {
        let raw = TextureFormat::Rgba8Unorm;
        let format = |word, samples, structured| {
            let state = GfxPassState::from_prepared(
                asset_material::runtime::state::compile_packed_state([word, 0], None, 0),
            )
            .apply_change_state_0_host(false);
            exact_colour_target_format(raw, state, samples, structured)
        };
        let opaque_raw = format(0, 1, true);
        let opaque_srgb = format(0x4000_0000, 1, true);
        let blended_raw = format(0x165, 1, true);
        let blended_srgb = format(0x4000_0165, 1, true);
        assert_eq!(opaque_raw, TextureFormat::Rgba8UnormSrgb);
        assert_eq!(opaque_srgb, opaque_raw);
        assert_eq!(blended_raw, raw);
        assert_eq!(blended_srgb, opaque_raw);
        assert_eq!(format(0, 1, false), raw);
        assert_eq!(format(0, 4, true), raw);
        assert_eq!(
            srgb_output_flags(raw, opaque_raw, false),
            d3d9_sm3::DRAW_FLAG_SRGB_DECODE
        );
        assert_eq!(srgb_output_flags(raw, opaque_srgb, true), 0);
        assert_eq!(srgb_output_flags(raw, blended_raw, false), 0);
        assert_eq!(srgb_output_flags(raw, blended_srgb, true), 0);
        let mut runs = RetainedPassRuns::default();
        runs.rebuild_rows([
            (false, opaque_srgb != raw),
            (false, opaque_raw != raw),
            (false, blended_srgb != raw),
            (false, blended_raw != raw),
            (true, opaque_raw != raw),
        ]);
        assert_eq!(runs.phases[0].len(), 2);
        assert!(runs.phases[0][0].srgb);
        assert_eq!(runs.phases[0][0].rows, [0, 1, 2]);
        assert!(!runs.phases[0][1].srgb);
        assert_eq!(runs.phases[0][1].rows, [3]);
        assert_eq!(runs.phases[1].len(), 1);
        assert!(runs.phases[1][0].srgb);
    }
}
