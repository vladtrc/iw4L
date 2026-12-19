use asset_iw4::size as sz;

use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::zone::{
    GfxLightGridGeometry, GfxLightmapPair, GfxSunEffectsGeometry, GfxWorldGeometry,
    MAX_LIGHTMAP_PAGES, Ptr, Result, XFILE_BLOCK_RUNTIME, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream,
};

fn sun_material_ref(s: &ZoneStream<'_>) -> (Option<Ptr>, [u8; 32], u8) {
    let Some(material) = s.latest_material() else {
        return (None, [0; 32], 0);
    };
    let mut name = [0u8; 32];
    let len = material
        .name
        .and_then(|ptr| s.cstr(ptr).ok())
        .map(|text| {
            let bytes = text.as_bytes();
            let len = bytes.len().min(32);
            name[..len].copy_from_slice(&bytes[..len]);
            len as u8
        })
        .unwrap_or(0);
    (material.header, name, len)
}

crate::impl_fastfile_gfxworld_loaders!(iw4);

/// Select the few divergent IW4/IW5 world fields and walk sequences.
#[macro_export]
macro_rules! fastfile_gfx_family {
    (iw4, {$($iw4:tt)*}, {$($iw5:tt)*}) => {$($iw4)*};
    (iw5, {$($iw4:tt)*}, {$($iw5:tt)*}) => {$($iw5)*};
}
/// Shared world traversal using each family's wire types and size table.
#[macro_export]
macro_rules! impl_fastfile_gfxworld_loaders {
    ($family:ident) => {
        pub(super) fn load_gfxworld(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
        ) -> Result<()> {
            $crate::fastfile_walk_stage!($family, s, "gfx_world");
            let width = s.pointer_bytes();
            let world_size =
                $crate::fastfile_gfx_family!($family, { s.layout(sz::GFX_WORLD, 944) }, {
                    s.layout(sz::GFX_WORLD, 968)
                });
            $crate::fastfile_gfx_family!(
                $family,
                {
                    s.tag_alloc(0xffff, 4, world_size);
                },
                {}
            );
            let p = s.alloc_load(4, world_size)?;

            let plane_count = s.i32_at(p, s.layout(8, 16))?.max(0) as usize;
            let node_count = s.i32_at(p, s.layout(12, 20))?.max(0) as usize;
            let surface_count = s.u32_at(p, s.layout(16, 24))? as usize;
            let sky_count = s.i32_at(p, s.layout(20, 28))?.max(0) as usize;
            let sun_primary_light_count = s.u32_at(p, s.layout(28, 40))? as usize;
            let primary_light_count = s.u32_at(p, s.layout(32, 44))? as usize;
            $crate::fastfile_gfx_family!(
                $family,
                {
                    let sort_key_distortion = s.u32_at(p, s.layout(48, 60))?;
                },
                {}
            );

            s.push(XFILE_BLOCK_VIRTUAL)?;
            follow_name(s, p, 0)?;
            s.follow_string(p, s.layout(4, 8))?;

            $crate::fastfile_walk_stage!($family, s, "gfx_world.skies");
            let mut first_sky_image = None;
            let sky = s.layout(sz::GFX_SKY, 32);
            let skies = s.plain_array(p, s.layout(24, 32), 4, sky, sky_count)?;
            if let Some(skies_ptr) = skies {
                for i in 0..sky_count {
                    let row = skies_ptr.at(i * sky);
                    let start_surfs = s.i32_at(row, 0)?.max(0) as usize;
                    s.plain_array(row, s.layout(4, 8), 4, 4, start_surfs)?;
                    let image = row.at(s.layout(8, 16));
                    asset_ptr_at(s, links, AssetType::Image, image)?;
                    if first_sky_image.is_none() {
                        first_sky_image = Some(image);
                    }
                }
            }

            $crate::fastfile_walk_stage!($family, s, "gfx_world.dpvs_planes");
            let dp = p.at(s.layout(52, 64));
            let cell_count = s.i32_at(dp, 0)?.max(0) as usize;
            let planes = s.plain_array(dp, s.layout(4, 8), 4, sz::CPLANE, plane_count)?;
            let nodes = s.plain_array(dp, s.layout(8, 16), 2, 2, node_count)?;
            runtime_array(s, dp, s.layout(12, 24), 4, 4, cell_count * 512)?;

            $crate::fastfile_walk_stage!($family, s, "gfx_world.aabb_trees");
            let aabb_counts = s.plain_array(p, s.layout(68, 96), 4, 4, cell_count)?;
            let mut aabb_node_count = 0usize;
            let aabb_trees = s.plain_array(p, s.layout(72, 104), 128, width, cell_count)?;
            if let Some(trees) = aabb_trees {
                let aabb_tree = s.layout(sz::GFX_AABB_TREE, 56);
                for i in 0..cell_count {
                    if s.begin_body(trees.at(i * width))? {
                        let count = match aabb_counts {
                            Some(counts) => s.i32_at(counts, i * 4)?.max(0) as usize,
                            None => 0,
                        };
                        aabb_node_count += count;
                        let aabbs = s.alloc_load(4, aabb_tree * count)?;
                        s.fixup_slot(trees.at(i * width), aabbs)?;
                        for j in 0..count {
                            let aabb = aabbs.at(j * aabb_tree);
                            let smodel_index_count = s.u16_at(aabb, 34)? as usize;
                            s.plain_array(aabb, s.layout(36, 40), 2, 2, smodel_index_count)?;
                        }
                    }
                }
            }

            $crate::fastfile_walk_stage!($family, s, "gfx_world.cells");
            let mut portal_count = 0usize;
            let cell = $crate::fastfile_gfx_family!($family, { s.layout(sz::GFX_CELL, 56) }, {
                s.layout(sz::GFX_CELL, 72)
            });
            let cells = s.plain_array(p, s.layout(76, 112), 4, cell, cell_count)?;
            if let Some(cells_ptr) = cells {
                let portal = s.layout(sz::GFX_PORTAL, 80);
                for i in 0..cell_count {
                    let row = cells_ptr.at(i * cell);
                    let cell_portals = s.i32_at(row, 24)?.max(0) as usize;
                    portal_count += cell_portals;
                    if let Some(portals) =
                        s.plain_array(row, s.layout(28, 32), 4, portal, cell_portals)?
                    {
                        for j in 0..cell_portals {
                            let pr = portals.at(j * portal);
                            let vertex_count = s.u8_at(pr, s.layout(34, 50))? as usize;
                            s.plain_array(pr, s.layout(28, 40), 4, 12, vertex_count)?;
                        }
                    }
                    let reflection_probe_count = s.u8_at(row, s.layout(32, 40))? as usize;
                    s.plain_array(row, s.layout(36, 48), 1, 1, reflection_probe_count)?;
                    $crate::fastfile_gfx_family!($family, {}, {
                        let reflection_probe_ref_count = s.u8_at(row, s.layout(0x28, 56))? as usize;
                        s.plain_array(row, s.layout(0x2c, 64), 1, 1, reflection_probe_ref_count)?;
                    });
                }
            }

            $crate::fastfile_walk_stage!($family, s, "gfx_world.draw");
            let draw = load_gfxworld_draw(s, links, p.at(s.layout(80, 120)))?;
            $crate::fastfile_walk_stage!($family, s, "gfx_world.light_grid");
            let mut light_grid = load_gfx_light_grid(
                s,
                p.at($crate::fastfile_gfx_family!(
                    $family,
                    { s.layout(152, 264) },
                    { s.layout(sz::GFX_WORLD_LIGHT_GRID_OFF, 288) }
                )),
            )?;
            let shift = $crate::fastfile_gfx_family!($family, { 0 }, { s.layout(12, 24) });

            $crate::fastfile_walk_stage!($family, s, "gfx_world.brush_models");
            let brush_model_count = s.i32_at(p, s.layout(208, 352) + shift)?.max(0) as usize;
            let brush_models = s.plain_array(
                p,
                s.layout(212, 360) + shift,
                4,
                sz::GFX_BRUSH_MODEL,
                brush_model_count,
            )?;

            let mut bounds = [0u32; 6];
            for (i, word) in bounds.iter_mut().enumerate() {
                *word = s.f32_at(p, s.layout(216, 368) + shift + i * 4)?.to_bits();
            }

            let material_memory = s.layout(sz::MATERIAL_MEMORY, 16);
            let material_memory_count = s.i32_at(p, s.layout(244, 396) + shift)?.max(0) as usize;
            if let Some(memories) = s.plain_array(
                p,
                s.layout(248, 400) + shift,
                4,
                material_memory,
                material_memory_count,
            )? {
                for i in 0..material_memory_count {
                    asset_ptr_at(
                        s,
                        links,
                        AssetType::Material,
                        memories.at(i * material_memory),
                    )?;
                }
            }

            $crate::fastfile_walk_stage!($family, s, "gfx_world.sun");
            let sun = p.at(s.layout(252, 408) + shift);
            let sprite = sun.at(s.layout(4, 8));
            let flare = sun.at(s.layout(8, 16));
            asset_ptr_at(s, links, AssetType::Material, sprite)?;
            $crate::fastfile_gfx_family!(
                $family,
                {
                    let (sprite_header, sprite_name, sprite_name_len) = sun_material_ref(s);
                },
                {}
            );
            asset_ptr_at(s, links, AssetType::Material, flare)?;
            $crate::fastfile_gfx_family!(
                $family,
                {
                    let (flare_header, flare_name, flare_name_len) = sun_material_ref(s);
                    let mut raw = [0u8; 112];
                    if let Ok(bytes) = s.slice_at(sun, 0, 112) {
                        raw[..bytes.len()].copy_from_slice(bytes);
                    }
                    let sun_effects = Some(GfxSunEffectsGeometry {
                        sprite,
                        flare,
                        sprite_header,
                        flare_header,
                        sprite_name,
                        sprite_name_len,
                        flare_name,
                        flare_name_len,
                        raw,
                    });
                },
                {}
            );

            let mut outdoor_lookup = [0u32; 16];
            let lookup_off = s.layout(348, 520) + shift;
            for (i, word) in outdoor_lookup.iter_mut().enumerate() {
                *word = s.f32_at(p, lookup_off + i * 4)?.to_bits();
            }
            let outdoor_slot = p.at(s.layout(412, 584) + shift);
            asset_ptr_at(s, links, AssetType::Image, outdoor_slot)?;
            let outdoor_image = match s.ptr_at(outdoor_slot, 0)? {
                ZonePtr::Null => None,
                _ => Some(outdoor_slot),
            };

            $crate::fastfile_walk_stage!($family, s, "gfx_world.runtime");
            let dyn_dpvs = p.at(s.layout(564, 840) + shift);
            let dyn_model_count = s.u32_at(dyn_dpvs, 8)? as usize;
            let dyn_brush_count = s.u32_at(dyn_dpvs, 12)? as usize;
            let non_sun_lights =
                primary_light_count.saturating_sub(sun_primary_light_count.saturating_add(1));
            for (off, align, elem, count) in [
                (
                    s.layout(416, 592),
                    4,
                    4,
                    cell_count * cell_count.div_ceil(32),
                ),
                (s.layout(420, 600), 4, 4, cell_count.div_ceil(32)),
                (s.layout(424, 608), 4, 6, dyn_model_count),
                (s.layout(428, 616), 4, 4, dyn_brush_count),
                (s.layout(432, 624), 4, 4, non_sun_lights * 8192),
                (s.layout(436, 632), 4, 4, dyn_model_count * non_sun_lights),
                (s.layout(440, 640), 4, 4, dyn_brush_count * non_sun_lights),
                (s.layout(444, 648), 1, 1, dyn_model_count),
            ] {
                runtime_array(s, p, off + shift, align, elem, count)?;
            }

            let shadow_geometry =
                load_shadow_geometry(s, p, s.layout(448, 656) + shift, primary_light_count)?;
            $crate::fastfile_walk_stage!($family, s, "gfx_world.light_regions");
            let light_regions =
                load_light_regions(s, p, s.layout(452, 664) + shift, primary_light_count)?;

            $crate::fastfile_walk_stage!($family, s, "gfx_world.dpvs_static");
            let dpvs_static_off = s.layout(456, 672) + shift;
            let dpvs = load_gfx_dpvs_static(s, links, p.at(dpvs_static_off), surface_count)?;
            load_gfx_dpvs_dynamic(s, dyn_dpvs, cell_count)?;

            let hero_count = s.u32_at(p, s.layout(616, 924) + shift)? as usize;
            let hero_lights = s.plain_array(
                p,
                s.layout(620, 928) + shift,
                4,
                sz::GFX_HERO_ONLY_LIGHT,
                hero_count,
            )?;
            s.pop()?;

            $crate::fastfile_gfx_family!(
                $family,
                {
                    light_grid.hero_light_count = hero_count;
                    light_grid.hero_lights = hero_lights;
                    s.record_gfx_world(GfxWorldGeometry {
                        sun_effects,
                        sort_key_distortion: Some(sort_key_distortion),
                        surfaces: dpvs.surfaces,
                        surface_count,
                        cell_count,
                        plane_count,
                        node_count,
                        portal_count,
                        aabb_node_count,
                        first_sky_image,
                        skies,
                        sky_count,
                        outdoor_image,
                        outdoor_lookup,
                        light_grid,
                        sun_primary_light_count,
                        primary_light_count,
                        planes,
                        nodes,
                        cells,
                        aabb_tree_counts: aabb_counts,
                        aabb_trees,
                        dpvs_static: Some(p.at(dpvs_static_off)),
                        smodel_count: dpvs.smodel_count,
                        static_surface_count: dpvs.static_surface_count,
                        static_surface_count_no_decal: dpvs.static_surface_count_no_decal,
                        lit_opaque_surfs_begin: dpvs.lit_opaque_surfs_begin,
                        lit_opaque_surfs_end: dpvs.lit_opaque_surfs_end,
                        lit_trans_surfs_begin: dpvs.lit_trans_surfs_begin,
                        lit_trans_surfs_end: dpvs.lit_trans_surfs_end,
                        shadow_caster_surfs_begin: dpvs.shadow_caster_surfs_begin,
                        shadow_caster_surfs_end: dpvs.shadow_caster_surfs_end,
                        emissive_surfs_begin: dpvs.emissive_surfs_begin,
                        emissive_surfs_end: dpvs.emissive_surfs_end,
                        sorted_surf_index: dpvs.sorted_surf_index,
                        smodel_insts: dpvs.smodel_insts,
                        surfaces_bounds: dpvs.surfaces_bounds,
                        smodel_draw_insts: dpvs.smodel_draw_insts,
                        dyn_model_count,
                        dyn_brush_count,
                        light_regions,
                        shadow_geometry,
                        model_count: brush_model_count,
                        models: brush_models,
                        bounds: Some(bounds),
                        ..draw
                    });
                },
                {
                    let _ = (
                        aabb_node_count,
                        portal_count,
                        brush_models,
                        shadow_geometry,
                        hero_lights,
                    );
                    let _ = &mut light_grid;
                    s.record_gfx_world(GfxWorldGeometry {
                        bounds: Some(bounds),
                        vertices: draw.vertices,
                        vertex_count: draw.vertex_count,
                        vertex_layer: draw.vertex_layer,
                        vertex_layer_size: draw.vertex_layer_size,
                        indices: draw.indices,
                        index_count: draw.index_count,
                        surfaces: dpvs.surfaces,
                        surface_count,
                        lightmap_count: draw.lightmap_count,
                        lightmaps: draw.lightmaps,
                        first_lightmap_primary: draw.lightmaps[0].primary,
                        first_lightmap_secondary: draw.lightmaps[0].secondary,
                        first_sky_image,
                        skies,
                        sky_count,
                        outdoor_image,
                        outdoor_lookup,
                        reflection_probes: draw.reflection_probes,
                        reflection_probe_origins: draw.reflection_probe_origins,
                        reflection_probe_count: draw.reflection_probe_count,
                        light_grid,
                        sun_primary_light_count,
                        primary_light_count,
                        light_regions,
                        cell_count,
                        plane_count,
                        node_count,
                        planes,
                        nodes,
                        cells,
                        aabb_tree_counts: aabb_counts,
                        aabb_trees,
                        smodel_count: dpvs.smodel_count,
                        static_surface_count: dpvs.static_surface_count,
                        static_surface_count_no_decal: dpvs.static_surface_count_no_decal,
                        lit_surfs_begin: dpvs.lit_opaque_surfs_begin,
                        lit_surfs_end: dpvs.lit_opaque_surfs_end,
                        lit_trans_surfs_begin: dpvs.lit_trans_surfs_begin,
                        lit_trans_surfs_end: dpvs.lit_trans_surfs_end,
                        emissive_surfs_begin: dpvs.emissive_surfs_begin,
                        emissive_surfs_end: dpvs.emissive_surfs_end,
                        sorted_surf_index: dpvs.sorted_surf_index,
                        smodel_insts: dpvs.smodel_insts,
                        surfaces_bounds: dpvs.surfaces_bounds,
                        smodel_draw_insts: dpvs.smodel_draw_insts,
                        dpvs_static: Some(p.at(dpvs_static_off)),
                    });
                }
            );
            Ok(())
        }

        $crate::fastfile_gfx_family!(
            $family,
            {
                #[derive(Default)]
                struct DpvsStaticLoad {
                    surfaces: Option<Ptr>,
                    smodel_count: usize,
                    static_surface_count: usize,
                    static_surface_count_no_decal: usize,
                    lit_opaque_surfs_begin: u32,
                    lit_opaque_surfs_end: u32,
                    lit_trans_surfs_begin: u32,
                    lit_trans_surfs_end: u32,
                    shadow_caster_surfs_begin: u32,
                    shadow_caster_surfs_end: u32,
                    emissive_surfs_begin: u32,
                    emissive_surfs_end: u32,
                    sorted_surf_index: Option<Ptr>,
                    smodel_insts: Option<Ptr>,
                    surfaces_bounds: Option<Ptr>,
                    smodel_draw_insts: Option<Ptr>,
                }
            },
            {
                struct DrawLoad {
                    vertices: Option<Ptr>,
                    vertex_count: usize,
                    vertex_layer: Option<Ptr>,
                    vertex_layer_size: usize,
                    indices: Option<Ptr>,
                    index_count: usize,
                    lightmap_count: usize,
                    lightmaps: [GfxLightmapPair; MAX_LIGHTMAP_PAGES],
                    reflection_probes: Option<Ptr>,
                    reflection_probe_origins: Option<Ptr>,
                    reflection_probe_count: usize,
                }

                #[derive(Default)]
                struct DpvsStaticLoad {
                    surfaces: Option<Ptr>,
                    smodel_count: usize,
                    static_surface_count: usize,
                    static_surface_count_no_decal: usize,
                    lit_opaque_surfs_begin: u32,
                    lit_opaque_surfs_end: u32,
                    lit_trans_surfs_begin: u32,
                    lit_trans_surfs_end: u32,
                    emissive_surfs_begin: u32,
                    emissive_surfs_end: u32,
                    sorted_surf_index: Option<Ptr>,
                    smodel_insts: Option<Ptr>,
                    surfaces_bounds: Option<Ptr>,
                    smodel_draw_insts: Option<Ptr>,
                }
            }
        );

        fn load_gfxworld_draw(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
            p: Ptr,
        ) -> Result<$crate::fastfile_gfx_family!($family, { GfxWorldGeometry }, { DrawLoad })> {
            // IW5 inserts a probe-reference count and two pointers before
            // the lightmap count (including padding on the wide wire).
            // All following draw-table offsets are shifted by that same amount.
            let extra = $crate::fastfile_gfx_family!($family, { 0 }, { 3 * s.pointer_bytes() });
            let runtime_stride =
                $crate::fastfile_gfx_family!($family, { s.pointer_bytes() }, { 4 });
            let probe_count = s.i32_at(p, 0)?.max(0) as usize;
            $crate::fastfile_gfx_family!($family, {}, {
                let probe_ref_count = s.u32_at(p, s.layout(0x10, 32))? as usize;
            });
            let lightmap_count = s.i32_at(p, s.layout(16, 32) + extra)?.max(0) as usize;

            let mut reflection_probes = None;
            if s.begin_body(p.at(s.layout(4, 8)))? {
                let a = s.alloc_load(4, s.pointer_bytes() * probe_count)?;
                reflection_probes = Some(a);
                for i in 0..probe_count {
                    asset_ptr_at(s, links, AssetType::Image, a.at(i * s.pointer_bytes()))?;
                }
            }
            let reflection_probe_origins = s.plain_array(p, s.layout(8, 16), 4, 12, probe_count)?;
            runtime_array(s, p, s.layout(12, 24), 4, runtime_stride, probe_count)?;

            $crate::fastfile_gfx_family!($family, {}, {
                s.plain_array(p, s.layout(0x14, 40), 4, 12, probe_ref_count)?;
                s.plain_array(p, s.layout(0x18, 48), 1, 1, probe_ref_count)?;
            });
            let mut lightmaps = [GfxLightmapPair::default(); MAX_LIGHTMAP_PAGES];
            if let Some(a) = s.plain_array(
                p,
                s.layout(20, 40) + extra,
                4,
                s.layout(sz::GFX_LIGHTMAP_ARRAY, 16),
                lightmap_count,
            )? {
                let retain = lightmap_count.min(MAX_LIGHTMAP_PAGES);
                for (i, lightmaps_entry) in lightmaps[..lightmap_count].iter_mut().enumerate() {
                    let lightmap = a.at(i * s.layout(sz::GFX_LIGHTMAP_ARRAY, 16));
                    let serial = s.image_serial();
                    asset_ptr_at(s, links, AssetType::Image, lightmap.at(0))?;
                    let primary = if s.image_serial() != serial {
                        s.latest_image()
                    } else {
                        None
                    };
                    let serial = s.image_serial();
                    asset_ptr_at(s, links, AssetType::Image, lightmap.at(s.layout(4, 8)))?;
                    let secondary = if s.image_serial() != serial {
                        s.latest_image()
                    } else {
                        None
                    };
                    if i < retain {
                        (*lightmaps_entry) = GfxLightmapPair { primary, secondary };
                    }
                }
            }
            runtime_array(
                s,
                p,
                s.layout(24, 48) + extra,
                4,
                runtime_stride,
                lightmap_count,
            )?;
            runtime_array(
                s,
                p,
                s.layout(28, 56) + extra,
                4,
                runtime_stride,
                lightmap_count,
            )?;

            asset_ptr_at(s, links, AssetType::Image, p.at(s.layout(32, 64) + extra))?;
            asset_ptr_at(s, links, AssetType::Image, p.at(s.layout(36, 72) + extra))?;

            let vertex_count = s.i32_at(p, s.layout(40, 80) + extra)?.max(0) as usize;
            let vertices = s.plain_array(
                p,
                s.layout(44, 88) + extra,
                4,
                sz::GFX_WORLD_VERTEX,
                vertex_count,
            )?;

            let vertex_data_size = s.i32_at(p, s.layout(52, 104) + extra)?.max(0) as usize;
            let _vertex_layer =
                s.plain_array(p, s.layout(56, 112) + extra, 1, 1, vertex_data_size)?;

            let index_count = s.i32_at(p, s.layout(64, 128) + extra)?.max(0) as usize;
            let indices = s.plain_array(p, s.layout(68, 136) + extra, 2, 2, index_count)?;

            $crate::fastfile_gfx_family!(
                $family,
                {
                    Ok(GfxWorldGeometry {
                        vertices,
                        vertex_count,
                        indices,
                        index_count,
                        lightmap_count,
                        lightmaps,
                        first_lightmap_primary: lightmaps[0].primary,
                        first_lightmap_secondary: lightmaps[0].secondary,
                        reflection_probes,
                        reflection_probe_origins,
                        reflection_probe_count: probe_count,
                        ..Default::default()
                    })
                },
                {
                    Ok(DrawLoad {
                        vertices,
                        vertex_count,
                        vertex_layer: _vertex_layer,
                        vertex_layer_size: vertex_data_size,
                        indices,
                        index_count,
                        lightmap_count,
                        lightmaps,
                        reflection_probes,
                        reflection_probe_origins,
                        reflection_probe_count: probe_count,
                    })
                }
            )
        }

        fn load_gfx_light_grid(s: &mut ZoneStream<'_>, p: Ptr) -> Result<GfxLightGridGeometry> {
            let has_light_regions = s.u8_at(p, 0)? != 0;
            let sun_primary_light_index = s.u32_at(p, 4)?;
            let mins = [s.u16_at(p, 8)?, s.u16_at(p, 10)?, s.u16_at(p, 12)?];
            let maxs = [s.u16_at(p, 14)?, s.u16_at(p, 16)?, s.u16_at(p, 18)?];
            let row_axis = s.u32_at(p, 20)?;
            let col_axis = s.u32_at(p, 24)?;

            let rows = match (mins.get(row_axis as usize), maxs.get(row_axis as usize)) {
                (Some(&lo), Some(&hi)) => usize::from(hi).saturating_sub(usize::from(lo)) + 1,
                _ => 0,
            };
            let row_data_start = s.plain_array(p, s.layout(28, 32), 2, 2, rows)?;

            let raw_size = s.i32_at(p, s.layout(32, 40))?.max(0) as usize;
            let raw_row_data = s.plain_array(p, s.layout(36, 48), 1, 1, raw_size)?;

            let entry_count = s.i32_at(p, s.layout(40, 56))?.max(0) as usize;
            let entries = s.plain_array(p, s.layout(44, 64), 4, 4, entry_count)?;

            let color_count = s.i32_at(p, s.layout(48, 72))?.max(0) as usize;
            let colors = s.plain_array(
                p,
                s.layout(52, 80),
                4,
                sz::GFX_LIGHT_GRID_COLORS,
                color_count,
            )?;
            Ok(GfxLightGridGeometry {
                has_light_regions,
                sun_primary_light_index,
                mins,
                maxs,
                row_axis,
                col_axis,
                row_data_start,
                row_count: rows,
                raw_row_data,
                raw_row_data_size: raw_size,
                entries,
                entry_count,
                colors,
                color_count,
                ..Default::default()
            })
        }

        fn load_gfx_dpvs_static(
            s: &mut ZoneStream<'_>,
            links: &mut dyn AssetLinkSink,
            p: Ptr,
            surface_count: usize,
        ) -> Result<DpvsStaticLoad> {
            let smodel_count = s.u32_at(p, 0)? as usize;
            let static_surface_count = s.u32_at(p, 4)? as usize;
            let static_surface_count_no_decal = s.u32_at(p, 8)? as usize;
            let lit_opaque_surfs_begin = s.u32_at(p, 12)?;
            let lit_opaque_surfs_end = s.u32_at(p, 16)?;
            let lit_trans_surfs_begin = s.u32_at(p, 20)?;
            let lit_trans_surfs_end = s.u32_at(p, 24)?;
            $crate::fastfile_gfx_family!(
                $family,
                {
                    let shadow_caster_surfs_begin = s.u32_at(p, 28)?;
                    let shadow_caster_surfs_end = s.u32_at(p, 32)?;
                },
                {}
            );
            let emissive_surfs_begin = s.u32_at(p, 36)?;
            let emissive_surfs_end = s.u32_at(p, 40)?;

            for field in [s.layout(52, 56), s.layout(56, 64), s.layout(60, 72)] {
                runtime_array(s, p, field, 1, 1, smodel_count)?;
            }
            for field in [s.layout(64, 80), s.layout(68, 88), s.layout(72, 96)] {
                runtime_array(s, p, field, 1, 1, static_surface_count)?;
            }

            let sorted_surf_index = s.plain_array(
                p,
                s.layout(76, 104),
                2,
                2,
                static_surface_count + static_surface_count_no_decal,
            )?;
            let smodel_insts = s.plain_array(
                p,
                s.layout(80, 112),
                4,
                sz::GFX_STATIC_MODEL_INST,
                smodel_count,
            )?;

            let surfaces = s.plain_array(
                p,
                s.layout(84, 120),
                4,
                s.layout(sz::GFX_SURFACE, 32),
                surface_count,
            )?;
            if let Some(arr) = surfaces {
                for i in 0..surface_count {
                    asset_ptr_at(
                        s,
                        links,
                        AssetType::Material,
                        arr.at(i * s.layout(sz::GFX_SURFACE, 32) + 16),
                    )?;
                }
            }

            let surfaces_bounds = s.plain_array(
                p,
                s.layout(88, 128),
                4,
                sz::GFX_SURFACE_BOUNDS,
                surface_count,
            )?;

            let smodel_draw_insts = s.plain_array(
                p,
                s.layout(92, 136),
                4,
                s.layout(sz::GFX_STATIC_MODEL_DRAW_INST, 88),
                smodel_count,
            )?;
            if let Some(insts) = smodel_draw_insts {
                for i in 0..smodel_count {
                    let inst = insts.at(i * s.layout(sz::GFX_STATIC_MODEL_DRAW_INST, 88));
                    asset_ptr_at(s, links, AssetType::XModel, inst.at(s.layout(0x34, 56)))?;
                }
            }

            runtime_array(s, p, s.layout(96, 144), 8, 8, surface_count)?;
            let sun_shadow_count = s.u32_at(p, 48)? as usize;
            runtime_array(s, p, s.layout(100, 152), 128, 4, sun_shadow_count)?;

            let dpvs = DpvsStaticLoad {
                surfaces,
                smodel_count,
                static_surface_count,
                static_surface_count_no_decal,
                lit_opaque_surfs_begin,
                lit_opaque_surfs_end,
                lit_trans_surfs_begin,
                lit_trans_surfs_end,
                emissive_surfs_begin,
                emissive_surfs_end,
                sorted_surf_index,
                smodel_insts,
                surfaces_bounds,
                smodel_draw_insts,
                ..Default::default()
            };
            $crate::fastfile_gfx_family!(
                $family,
                {
                    Ok(DpvsStaticLoad {
                        shadow_caster_surfs_begin,
                        shadow_caster_surfs_end,
                        ..dpvs
                    })
                },
                { Ok(dpvs) }
            )
        }

        fn load_gfx_dpvs_dynamic(s: &mut ZoneStream<'_>, p: Ptr, cell_count: usize) -> Result<()> {
            let word_count = [s.u32_at(p, 0)? as usize, s.u32_at(p, 4)? as usize];
            for (ty, word_count_entry) in word_count[..2].iter().enumerate() {
                runtime_array(
                    s,
                    p,
                    16 + ty * s.pointer_bytes(),
                    4,
                    4,
                    (*word_count_entry) * cell_count,
                )?;
            }
            // IW4 stores each type's three visibility arrays consecutively; IW5
            // consumes model/brush arrays interleaved for each visibility class.
            for index in $crate::fastfile_gfx_family!($family, { [0, 1, 2, 3, 4, 5] }, {
                [0, 3, 1, 4, 2, 5]
            }) {
                runtime_array(
                    s,
                    p,
                    s.layout(24, 32) + index * s.pointer_bytes(),
                    16,
                    1,
                    32 * word_count[index / 3],
                )?;
            }
            Ok(())
        }

        fn runtime_array(
            s: &mut ZoneStream<'_>,
            p: Ptr,
            field: usize,
            align: usize,
            elem: usize,
            count: usize,
        ) -> Result<()> {
            if s.begin_body(p.at(field))? {
                s.push(XFILE_BLOCK_RUNTIME)?;
                $crate::fastfile_gfx_family!(
                    $family,
                    {
                        s.tag_alloc(field as u32, align, elem * count);
                        s.alloc_load(align, elem * count)?;
                    },
                    {
                        s.alloc_load(align, elem.saturating_mul(count))?;
                    }
                );
                s.pop()?;
            }
            Ok(())
        }

        fn load_shadow_geometry(
            s: &mut ZoneStream<'_>,
            p: Ptr,
            field: usize,
            primary_light_count: usize,
        ) -> Result<Option<Ptr>> {
            let shadow_geometry = s.plain_array(
                p,
                field,
                4,
                s.layout(sz::GFX_SHADOW_GEOMETRY, 24),
                primary_light_count,
            )?;
            if let Some(shadows) = shadow_geometry {
                for i in 0..primary_light_count {
                    let shadow = shadows.at(i * s.layout(sz::GFX_SHADOW_GEOMETRY, 24));
                    let surface_count = s.u16_at(shadow, 0)? as usize;
                    let smodel_count = s.u16_at(shadow, 2)? as usize;
                    s.plain_array(shadow, s.layout(4, 8), 2, 2, surface_count)?;
                    s.plain_array(shadow, s.layout(8, 16), 2, 2, smodel_count)?;
                }
            }

            Ok(shadow_geometry)
        }

        fn load_light_regions(
            s: &mut ZoneStream<'_>,
            p: Ptr,
            field: usize,
            primary_light_count: usize,
        ) -> Result<Option<Ptr>> {
            let light_regions = s.plain_array(
                p,
                field,
                4,
                s.layout(sz::GFX_LIGHT_REGION, 16),
                primary_light_count,
            )?;
            if let Some(regions) = light_regions {
                for i in 0..primary_light_count {
                    let region = regions.at(i * s.layout(sz::GFX_LIGHT_REGION, 16));
                    let count = s.u32_at(region, 0)? as usize;
                    if let Some(hulls) = s.plain_array(
                        region,
                        s.layout(4, 8),
                        4,
                        s.layout(sz::GFX_LIGHT_REGION_HULL, 88),
                        count,
                    )? {
                        for j in 0..count {
                            let hull = hulls.at(j * s.layout(sz::GFX_LIGHT_REGION_HULL, 88));
                            let axis_count = s.u32_at(hull, 72)? as usize;
                            s.plain_array(hull, s.layout(76, 80), 4, 20, axis_count)?;
                        }
                    }
                }
            }

            Ok(light_regions)
        }
    };
}
