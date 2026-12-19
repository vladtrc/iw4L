use super::encode::RecordMesh;
use super::{ExactTessBind, PreparedExactDraw};
use crate::contracts::SunShadowViewport;
use crate::drawsurf::backend::{D3dScissorRect, SHADOWMAP_CLEAR_Z};
use crate::drawsurf::exact_pipeline::ExactPipelineRegistry;
use crate::drawsurf::shadowmap_sun_gpu::scissor_xywh;
use wgpu::{BindGroup, Buffer, TextureView};
use wgpu::{
    CommandEncoder, IndexFormat, LoadOp, Operations, RenderPassColorAttachment,
    RenderPassDepthStencilAttachment, RenderPassDescriptor, StoreOp,
};

#[derive(Clone, Copy)]
pub(super) struct ShadowGeometry<'a> {
    pub(super) world: RecordMesh<'a>,
    pub(super) smodel: RecordMesh<'a>,
    pub(super) skinned: RecordMesh<'a>,
    pub(super) xmodel: RecordMesh<'a>,
    pub(super) smodel_index_epochs: &'a [Buffer],
    pub(super) xmodel_index_epochs: &'a [Buffer],
    pub(super) world_layer: Option<&'a Buffer>,
    pub(super) world_effect: Option<&'a Buffer>,
}

impl<'a> ShadowGeometry<'a> {
    fn mesh(&self, tess: ExactTessBind, epoch: u32) -> Option<RecordMesh<'a>> {
        let mut mesh = match tess {
            ExactTessBind::World => self.world,
            ExactTessBind::Smodel => self.smodel,
            ExactTessBind::SmodelSkinned => self.skinned,
            ExactTessBind::XModel => self.xmodel,
            _ => return None,
        };
        if tess == ExactTessBind::Smodel {
            mesh.index = self.smodel_index_epochs.get(epoch as usize);
        } else if tess == ExactTessBind::XModel {
            mesh.index = self.xmodel_index_epochs.get(epoch as usize);
        }
        Some(mesh)
    }
}

pub(super) struct SunIndirect<'a> {
    pub(super) buffer: &'a Buffer,
    pub(super) counts: &'a Buffer,
    pub(super) groups: &'a [super::gpu_cull::SunGroup],
    pub(super) base: u32,
}

pub(super) struct ShadowPassSubpass<'a> {
    pub(super) constants_bind: Option<&'a BindGroup>,
    pub(super) scissor: D3dScissorRect,
    pub(super) viewport: SunShadowViewport,
    pub(super) tile_clear: Option<&'a wgpu::RenderPipeline>,
    pub(super) sun_indirect: Option<SunIndirect<'a>>,
    pub(super) draws: ShadowDrawSlice<'a>,
    pub(super) direct_draws: &'a [PreparedExactDraw],
}

pub(super) enum ShadowDrawSlice<'a> {
    Single(&'a [PreparedExactDraw]),
    Chain(&'a [PreparedExactDraw], &'a [PreparedExactDraw]),
}

impl<'a> ShadowDrawSlice<'a> {
    fn iter(&self) -> impl Iterator<Item = &'a PreparedExactDraw> {
        let (a, b) = match *self {
            Self::Single(s) => (s, &[][..]),
            Self::Chain(a, b) => (a, b),
        };
        a.iter().chain(b.iter())
    }
}

pub(super) struct ShadowPassInputs<'a> {
    pub(super) registry: &'a ExactPipelineRegistry,
    pub(super) geometry: ShadowGeometry<'a>,
    pub(super) textures_bind: &'a [&'a BindGroup],
    pub(super) color_view: &'a TextureView,
    pub(super) depth_view: &'a TextureView,
    pub(super) cleared: bool,
}

#[derive(Default)]
pub(super) struct ShadowRecordResult {
    pub(super) indexed: u32,
}

pub(super) fn record_shadowmap_subpasses<'a>(
    encoder: &mut CommandEncoder,
    inputs: ShadowPassInputs<'_>,
    subpasses: &[ShadowPassSubpass<'a>],
    out_indexed: &mut [u32],
    label: &'static str,
) -> ShadowRecordResult {
    let ShadowPassInputs {
        registry,
        geometry,
        textures_bind,
        color_view,
        depth_view,
        cleared,
    } = inputs;
    let mut result = ShadowRecordResult::default();
    let attachments = [Some(RenderPassColorAttachment {
        view: color_view,
        resolve_target: None,
        ops: Operations {
            load: if cleared {
                LoadOp::Clear(wgpu::Color::WHITE)
            } else {
                LoadOp::Load
            },
            store: StoreOp::Store,
        },
        depth_slice: None,
    })];
    let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some(label),
        color_attachments: &attachments,
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(Operations {
                load: if cleared {
                    LoadOp::Clear(SHADOWMAP_CLEAR_Z)
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            }),
            stencil_ops: Some(Operations {
                load: if cleared {
                    LoadOp::Clear(0)
                } else {
                    LoadOp::Load
                },
                store: StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    let mut bound_pipeline = None;
    let mut bound_tess = None;
    let mut bound_epoch = None;
    let mut bound_depth: Option<(SunShadowViewport, f32, f32)> = None;
    let mut bound_constants: Option<*const BindGroup> = None;
    let mut bound_textures = None;
    let mut bound_slice = None;

    for (sub_i, sub) in subpasses.iter().enumerate() {
        let (sx, sy, sw, sh) = scissor_xywh(sub.scissor);
        let vp = sub.viewport;
        if sw > 0 && sh > 0 {
            pass.set_scissor_rect(sx, sy, sw, sh);
        }
        if let Some(pipeline) = sub.tile_clear {
            pass.set_viewport(
                vp.x as f32,
                vp.y as f32,
                vp.width as f32,
                vp.height as f32,
                0.,
                1.,
            );
            pass.set_stencil_reference(0);
            pass.set_pipeline(pipeline);
            pass.draw(0..3, 0..1);
            bound_pipeline = None;
            bound_tess = None;
            bound_epoch = None;
            bound_depth = Some((vp, 0.0, 1.0));
        }
        let mut indexed = 0u32;
        let mut groups = sub
            .sun_indirect
            .as_ref()
            .map_or(&[][..], |lane| lane.groups)
            .iter();
        let mut draws = sub.draws.iter();
        let mut draw_index = 0;
        let constants_bind = sub.constants_bind;
        let mut emit_draw =
            |draw: &'a PreparedExactDraw,
             indirect: Option<(&SunIndirect<'_>, &super::gpu_cull::SunGroup)>| {
                let Some(gpu_pipeline) = registry.ready(draw.pipeline) else {
                    diag::warn_once!(World, "shadow pipeline not ready");
                    return;
                };
                let (Some(constant_base), Some(constants_bind)) =
                    (draw.constant_base, constants_bind)
                else {
                    diag::warn_once!(World, "shadow constant arena missing");
                    return;
                };
                let Some(mesh) = geometry.mesh(draw.tess, draw.ring_epoch) else {
                    diag::warn_once!(World, "shadow tess kind unsupported");
                    return;
                };
                let (Some(vertex), Some(index)) = (mesh.vertex, mesh.index) else {
                    diag::warn_once!(World, "shadow tess buffer missing");
                    return;
                };
                let bind_changed = bound_pipeline != Some(draw.pipeline)
                    || bound_tess != Some(draw.tess)
                    || bound_epoch != Some(draw.ring_epoch);
                let depth_key = (vp, draw.depth_min, draw.depth_max);
                let depth_changed = bound_depth.is_none_or(|(bvp, bmin, bmax)| {
                    [bvp.x, bvp.y, bvp.width, bvp.height] != [vp.x, vp.y, vp.width, vp.height]
                        || bmin != draw.depth_min
                        || bmax != draw.depth_max
                });
                let slice = draw.slice_clip.as_deref();
                if bind_changed {
                    pass.set_pipeline(gpu_pipeline);
                    pass.set_vertex_buffer(0, vertex.slice(..));
                    if let Some(lighting) = mesh.lighting {
                        pass.set_vertex_buffer(1, lighting.slice(..));
                    }
                    if draw.tess == ExactTessBind::World
                        && let Some(effect) = geometry.world_effect
                    {
                        pass.set_vertex_buffer(2, effect.slice(..));
                    }
                    if draw.tess == ExactTessBind::World
                        && let Some(layer) = geometry.world_layer
                    {
                        pass.set_vertex_buffer(1, layer.slice(..));
                    }
                    pass.set_index_buffer(index.slice(..), IndexFormat::Uint32);
                    bound_pipeline = Some(draw.pipeline);
                    bound_tess = Some(draw.tess);
                    bound_epoch = Some(draw.ring_epoch);
                }

                if depth_changed {
                    pass.set_viewport(
                        vp.x as f32,
                        vp.y as f32,
                        vp.width as f32,
                        vp.height as f32,
                        draw.depth_min,
                        draw.depth_max,
                    );
                    bound_depth = Some(depth_key);
                }
                if bound_slice != slice {
                    if let Some(group) = draw.slice_clip.as_deref() {
                        pass.set_bind_group(2, Some(group), &[]);
                    }
                    bound_slice = slice;
                }
                let constants_ptr = std::ptr::from_ref(constants_bind);
                if bound_constants != Some(constants_ptr) {
                    pass.set_bind_group(0, Some(constants_bind), &[]);
                    bound_constants = Some(constants_ptr);
                }
                let Some(textures_bind) = textures_bind.get(draw.texture_chunk as usize) else {
                    diag::warn_once!(World, "shadow texture chunk missing");
                    return;
                };
                if bound_textures != Some(draw.texture_chunk) {
                    pass.set_bind_group(1, Some(*textures_bind), &[]);
                    bound_textures = Some(draw.texture_chunk);
                }
                if let Some((lane, group)) = indirect {
                    pass.multi_draw_indexed_indirect_count(
                        lane.buffer,
                        u64::from(group.first) * 20,
                        lane.counts,
                        u64::from(group.first) * 4,
                        group.count,
                    );
                    indexed = indexed.saturating_add(group.count);
                } else {
                    pass.draw_indexed(
                        draw.start..draw.start.saturating_add(draw.count),
                        0,
                        constant_base..constant_base.saturating_add(1),
                    );
                    indexed = indexed.saturating_add(1);
                }
            };
        while let Some(draw) = draws.next() {
            let index = draw_index;
            draw_index += 1;
            let indirect = if let Some(lane) = sub.sun_indirect.as_ref() {
                let row = lane.base + index as u32;
                let Some(group) = groups.next().filter(|group| group.first == row) else {
                    diag::warn_once!(World, "resident sun group ownership mismatch");
                    break;
                };
                let skip = group.count as usize - 1;
                if skip != 0 {
                    if draws.nth(skip - 1).is_none() {
                        diag::warn_once!(World, "resident sun group outside draw list");
                        break;
                    }
                    draw_index += skip;
                }
                Some((lane, group))
            } else {
                None
            };
            emit_draw(draw, indirect);
        }
        for draw in sub.direct_draws {
            emit_draw(draw, None);
        }
        if let Some(slot) = out_indexed.get_mut(sub_i) {
            *slot = indexed;
        }
        result.indexed = result.indexed.saturating_add(indexed);
    }
    drop(pass);
    result
}

pub(super) fn clear_empty_shadowmap_sun_partition_zero(
    encoder: &mut CommandEncoder,
    color_view: &wgpu::TextureView,
    depth_view: &wgpu::TextureView,
) {
    let attachments = [Some(RenderPassColorAttachment {
        view: color_view,
        resolve_target: None,
        ops: Operations {
            load: LoadOp::Clear(wgpu::Color::WHITE),
            store: StoreOp::Store,
        },
        depth_slice: None,
    })];
    let pass = encoder.begin_render_pass(&RenderPassDescriptor {
        label: Some("iw4_shadowmap_sun_partition_zero_empty"),
        color_attachments: &attachments,
        depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
            view: depth_view,
            depth_ops: Some(Operations {
                load: LoadOp::Clear(SHADOWMAP_CLEAR_Z),
                store: StoreOp::Store,
            }),
            stencil_ops: Some(Operations {
                load: LoadOp::Clear(0),
                store: StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    drop(pass);
}
