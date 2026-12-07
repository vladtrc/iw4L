use crate::contracts::{ShadowModelSpan, ShadowWorldSpan, ShadowGeometryStreams, RetainedDrawItem, RetainedDrawKind};
use lighting_iw4::SmodelSurfPath;
use dpvs_iw4::GfxDrawSurf;

pub fn build_shadow_geometry(
    draws: &[RetainedDrawItem],
    world_run_surfs: &[u16],
    world_ranges: &[(u32, u32)],
    world_vertex_count: u32,
    smodel_ranges: &[(u32, u32)],
    xmodel_ranges: &[(u32, u32)],
) -> ShadowGeometryStreams {
    let mut packed = ShadowGeometryStreams::default();
    for (draw_index, draw) in draws.iter().enumerate() {
        match draw.kind {
            RetainedDrawKind::World { surf, run, run_off, .. } => {
                if run > 1 {
                    let start = run_off as usize;
                    let end = start.saturating_add(usize::from(run));
                    if let Some(surfs) = world_run_surfs.get(start..end)
                        && surfs.len() == usize::from(run)
                    {
                        for &s in surfs {
                            push_world(
                                &mut packed,
                                draw_index as u32,
                                draw.key,
                                draw.material_rank,
                                s,
                                world_ranges,
                                world_vertex_count,
                            );
                        }
                        continue;
                    }
                }
                push_world(
                    &mut packed,
                    draw_index as u32,
                    draw.key,
                    draw.material_rank,
                    surf,
                    world_ranges,
                    world_vertex_count,
                );
            }
            RetainedDrawKind::Smodel { stream: Some(SmodelSurfPath::Rigid | SmodelSurfPath::Skinned), .. } => {
                push_smodel(&mut packed, draw_index as u32, draw, smodel_ranges);
            }
            RetainedDrawKind::XModel {
                surface,
                ..
            } => push_xmodel(
                &mut packed,
                draw_index as u32,
                draw.key,
                draw.material_rank,
                surface,
                xmodel_ranges,
            ),
            _ => {},
        }
    }
    packed
}

fn push_world(
    packed: &mut ShadowGeometryStreams,
    draw_index: u32,
    key: u64,
    material_rank: u32,
    surf: u16,
    world_ranges: &[(u32, u32)],
    world_vertex_count: u32,
) {
    let Some(&(index_start, index_count)) = world_ranges.get(usize::from(surf)) else {
        return;
    };
    if index_count < 3 {
        return;
    }
    packed.world.push(ShadowWorldSpan {
        sort_key: backend_setup_key(key, material_rank),
        tri_count: index_count / 3,
        base_index: index_start,
        first_vertex: 0,
        vertex_count: world_vertex_count,
    });
    packed.world_draw_indices.push(draw_index);
}

fn push_smodel(
    packed: &mut ShadowGeometryStreams,
    draw_index: u32,
    draw: &RetainedDrawItem,
    smodel_ranges: &[(u32, u32)],
) {
    let (dest, draw_indices, surface) = match draw.kind {
        RetainedDrawKind::Smodel {
            surface,
            stream: Some(SmodelSurfPath::Rigid),
            ..
        } => (
            &mut packed.smodel,
            &mut packed.smodel_draw_indices,
            surface,
        ),
        RetainedDrawKind::Smodel {
            surface,
            stream: Some(SmodelSurfPath::Skinned),
            ..
        } => (
            &mut packed.smodel_skinned,
            &mut packed.smodel_skinned_draw_indices,
            surface,
        ),
        _ => unreachable!("smodel packing requires a rigid or skinned draw"),
    };
    let Some(&(index_start, index_count)) = smodel_ranges.get(surface as usize) else {
        return;
    };
    if index_count < 3 {
        return;
    }
    dest.push(ShadowModelSpan {
        setup_key: backend_setup_key(draw.key, draw.material_rank),
        index_start,
        index_count: index_count / 3 * 3,
    });
    draw_indices.push(draw_index);
}

fn push_xmodel(
    packed: &mut ShadowGeometryStreams,
    draw_index: u32,
    key: u64,
    material_rank: u32,
    surface: u32,
    xmodel_ranges: &[(u32, u32)],
) {
    let Some(&(index_start, index_count)) = xmodel_ranges.get(surface as usize) else {
        return;
    };
    if index_count < 3 {
        return;
    }
    packed.xmodel.push(ShadowModelSpan {
        setup_key: backend_setup_key(key, material_rank),
        index_start,
        index_count: index_count / 3 * 3,
    });
    packed.xmodel_draw_indices.push(draw_index);
}

fn backend_setup_key(key: u64, material_rank: u32) -> u32 {
    let draw = GfxDrawSurf { packed: key };

    (material_rank & 0x7fff)
        | (u32::from(draw.scene_light_index()) << 16)
        | (u32::from(draw.surf_type()) << 24)
}
