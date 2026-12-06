use super::common::with_catalog;
use crate::assemble::drawsurf::tess::smodel::{SmodelGpuPlan, SmodelMeshSurfaces};
use dpvs_iw4::{GfxDrawSurfFields, material_sort_key_row, pack};
use glam::prelude::Mat4;
use render_frame::{RetainedDrawItem, RetainedDrawKind};
use std::collections::HashSet;

fn smodel_drawsurf_key(
    sort_key: u8,
    material_sorted_index: u32,
    object_id: u16,
    reflection_probe_index: u8,
    scene_light_index: u8,
    stream: lighting_iw4::SmodelSurfPath,
) -> u64 {
    pack(GfxDrawSurfFields {
        object_id,
        reflection_probe_index,
        scene_light_index,
        surf_type: lighting_iw4::smodel_surf_type(stream),
        material_sorted_index: render_material::sort_band(material_sorted_index),
        primary_sort_key: material_sort_key_row(sort_key),
        ..Default::default()
    })
    .packed
}

fn smodel_colour_emits(
    pass: SmodelDestinationPass,
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    authored: Option<assets::MaterialIndex>,
) -> bool {
    if pass != SmodelDestinationPass::Colour {
        return true;
    }
    authored
        .and_then(|id| catalog.derived(id))
        .is_none_or(|material| material.draw_rules.smodel_colour_emits)
}

fn smodel_sun_shadow_emits(
    pass: SmodelDestinationPass,
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    authored: Option<assets::MaterialIndex>,
) -> bool {
    if pass != SmodelDestinationPass::SunShadow {
        return true;
    }
    let Some(id) = authored else {
        return true;
    };
    catalog
        .derived(id)
        .map(|material| lighting_iw4::smodel_surf_sun_shadow_emits(material.info_game_flags))
        .unwrap_or(true)
}

#[derive(Clone, Copy, Default)]
pub(super) struct SmodelExpandStats {
    pub(super) emitted: u32,
    pub(super) skipped_custom: u32,
}

fn note_custom_only_skip(
    stats: SmodelExpandStats,
    placement: u32,
    custom_skip: Option<&mut HashSet<u32>>,
) {
    if stats.emitted == 0
        && stats.skipped_custom > 0
        && let Some(set) = custom_skip
    {
        set.insert(placement);
    }
}

pub(super) fn smodel_vis_skips_slot(smodel_vis: &[u8], slot: usize) -> bool {
    if smodel_vis.is_empty() {
        return false;
    }
    smodel_vis.get(slot).copied().unwrap_or(0) == 0
}

pub(super) fn smodel_lod_path(mesh: &SmodelMeshSurfaces, lod: usize) -> Option<lighting_iw4::SmodelSurfPath> {
    let bytes = mesh.xsurface_plus_1_by_lod.get(lod)?;
    let mut rigid = true;
    for byte in bytes {
        rigid &= (*byte)? == 0;
    }
    Some(if rigid {
        lighting_iw4::SmodelSurfPath::Rigid
    } else {
        lighting_iw4::SmodelSurfPath::Skinned
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SmodelDestinationPass {
    Colour,
    SunShadow,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SmodelBucketEmitSource {
    pub(super) placement: u32,
    pub(super) lod: u8,
    pub(super) world_from_local: Mat4,
    pub(super) lighting_handle: u32,
    pub(super) packed_lighting: Option<[u8; 4]>,
    pub(super) pass: SmodelDestinationPass,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct SmodelDestinationRecord {
    key: u64,
    surface: u32,
    material: u32,
    world_from_local: Mat4,
    lighting_handle: u32,
    pub(super) packed_lighting: Option<[u8; 4]>,
    placement: u32,
    visibility_slot: u32,
    stream: Option<lighting_iw4::SmodelSurfPath>,
    surface_samplers: crate::assemble::drawsurf::SurfaceSamplerInputs,
    material_rank: u32,
}

impl SmodelDestinationRecord {
    pub(super) fn placement(&self) -> u32 {
        self.placement
    }

    pub(super) fn into_item(
        self,
        catalog: &crate::assemble::drawsurf::material_runtime::RuntimeMaterialCatalog,
    ) -> RetainedDrawItem {
        with_catalog(
            self.key,
            self.material_rank,
            RetainedDrawKind::Smodel {
                surface: self.surface,
                material: self.material,
                world_from_local: self.world_from_local,
                lighting_handle: self.lighting_handle,
                packed_lighting: self.packed_lighting,
                placement: self.placement,
                visibility_slot: self.visibility_slot,
                owner_world_from_local: self.world_from_local,
                stream: self.stream,
            },
            self.surface_samplers,
            catalog,
        )
    }
}

pub(super) struct SmodelDestinationWriter<'a> {
    pub(super) smodel_plan: &'a SmodelGpuPlan,
    pub(super) catalog: &'a crate::assemble::drawsurf::RuntimeMaterialCatalog,
    pub(super) out: &'a mut Vec<SmodelDestinationRecord>,
}

impl SmodelDestinationWriter<'_> {
    pub(super) fn expand(
        &mut self,
        source: SmodelBucketEmitSource,
        source_path: Option<lighting_iw4::SmodelSurfPath>,
        custom_skip: Option<&mut HashSet<u32>>,
    ) -> SmodelExpandStats {
        let smodel_plan = self.smodel_plan;
        let catalog = self.catalog;
        let out = &mut *self.out;
        let mut stats = SmodelExpandStats::default();
        let Some(placement) = smodel_plan.placements.get(source.placement as usize) else {
            return stats;
        };
        let Some(mesh) = smodel_plan.meshes.get(placement.mesh) else {
            return stats;
        };
        let lod_surfs = mesh
            .surfaces_by_lod
            .get(usize::from(source.lod))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let Some(object_id) = source
            .placement
            .checked_add(1)
            .and_then(|id| u16::try_from(id).ok())
        else {
            return stats;
        };
        for &(surface, authored) in lod_surfs {
            if !smodel_colour_emits(source.pass, catalog, authored) {
                continue;
            }
            if !smodel_sun_shadow_emits(source.pass, catalog, authored) {
                stats.skipped_custom = stats.skipped_custom.saturating_add(1);
                continue;
            }
            let material = match source.pass {
                SmodelDestinationPass::Colour if placement.lit => smodel_plan
                    .lit_material_key
                    .get(&(authored, placement.reflection_probe_index))
                    .copied(),
                SmodelDestinationPass::Colour => {
                    smodel_plan.unlit_material_key.get(&authored).copied()
                }
                SmodelDestinationPass::SunShadow => smodel_plan
                    .lit_material_key
                    .get(&(authored, placement.reflection_probe_index))
                    .copied()
                    .or_else(|| smodel_plan.unlit_material_key.get(&authored).copied())
                    .or_else(|| smodel_plan.shadow_material_key.get(&authored).copied()),
            };
            let Some(material) = material else {
                continue;
            };
            let Some(mat) = smodel_plan.materials.get(material as usize) else {
                continue;
            };
            if source.pass == SmodelDestinationPass::Colour
                && placement.lit != mat.model_lighting_required
            {
                continue;
            }
            let Some(material_sorted_index) = mat.material_sorted_index else {
                continue;
            };
            let Some(source_path) = source_path else {
                continue;
            };
            let stream = source_path;
            out.push(SmodelDestinationRecord {
                material_rank: material_sorted_index,
                key: smodel_drawsurf_key(
                    mat.sort_key,
                    material_sorted_index,
                    object_id,
                    placement.reflection_probe_index,
                    placement.primary_light_index,
                    stream,
                ),
                surface,
                material,
                world_from_local: source.world_from_local,
                lighting_handle: source.lighting_handle,
                packed_lighting: source.packed_lighting,
                placement: source.placement,
                visibility_slot: placement.lighting_slot.unwrap_or(source.placement as usize)
                    as u32,
                stream: Some(stream),
                surface_samplers: crate::assemble::drawsurf::SurfaceSamplerInputs {
                    reflection_probe: Some(crate::assemble::drawsurf::SurfaceReflectionProbeId(
                        placement.reflection_probe_index,
                    )),
                    ..Default::default()
                },
            });
            stats.emitted = stats.emitted.saturating_add(1);
        }
        note_custom_only_skip(stats, source.placement, custom_skip);
        stats
    }

}
