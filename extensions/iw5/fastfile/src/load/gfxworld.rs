use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    GfxLightGridGeometry, GfxLightmapPair, GfxWorldGeometry, MAX_LIGHTMAP_PAGES, Ptr, Result,
    XFILE_BLOCK_RUNTIME, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream,
};

pub(super) fn load_gfxworld(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    s.walk_stage = "gfx_world";
    let width = s.pointer_bytes();
    let p = s.alloc_load(4, s.layout(sz::GFX_WORLD, 968))?;

    let plane_count = s.i32_at(p, s.layout(8, 16))?.max(0) as usize;
    let node_count = s.i32_at(p, s.layout(12, 20))?.max(0) as usize;
    let surface_count = s.u32_at(p, s.layout(16, 24))? as usize;
    let sky_count = s.i32_at(p, s.layout(20, 28))?.max(0) as usize;
    let sun_primary_light_count = s.u32_at(p, s.layout(28, 40))? as usize;
    let primary_light_count = s.u32_at(p, s.layout(32, 44))? as usize;

    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    s.follow_string(p, s.layout(4, 8))?;

    s.walk_stage = "gfx_world.skies";
    let mut first_sky_image = None;
    let sky = s.layout(sz::GFX_SKY, 32);
    let skies = s.plain_array(p, s.layout(24, 32), 4, sky, sky_count)?;
    if let Some(skies) = skies {
        for i in 0..sky_count {
            let row = skies.at(i * sky);
            let start_surfs = s.i32_at(row, 0)?.max(0) as usize;
            s.plain_array(row, s.layout(4, 8), 4, 4, start_surfs)?;
            let image = row.at(s.layout(8, 16));
            asset_ptr_at(s, links, AssetType::Image, image)?;
            if first_sky_image.is_none() {
                first_sky_image = Some(image);
            }
        }
    }

    s.walk_stage = "gfx_world.dpvs_planes";

    let dp = p.at(s.layout(0x34, 64));
    let cell_count = s.i32_at(dp, 0)?.max(0) as usize;
    let planes = s.plain_array(dp, s.layout(4, 8), 4, sz::CPLANE, plane_count)?;
    let nodes = s.plain_array(dp, s.layout(8, 16), 2, 2, node_count)?;
    runtime_array(s, dp, s.layout(12, 24), 4, 4, cell_count * 512)?;

    s.walk_stage = "gfx_world.aabb_trees";
    let aabb_counts = s.plain_array(p, s.layout(0x44, 96), 4, 4, cell_count)?;
    let aabb_trees = s.plain_array(p, s.layout(0x48, 104), 128, width, cell_count)?;
    if let Some(trees) = aabb_trees {
        let aabb_tree = s.layout(sz::GFX_AABB_TREE, 56);
        for i in 0..cell_count {
            if s.begin_body(trees.at(i * width))? {
                let count = match aabb_counts {
                    Some(counts) => s.i32_at(counts, i * 4)?.max(0) as usize,
                    None => 0,
                };
                let aabbs = s.alloc_load(4, aabb_tree * count)?;
                s.fixup_slot(trees.at(i * width), aabbs)?;
                for j in 0..count {
                    let aabb = aabbs.at(j * aabb_tree);
                    let smodel_index_count = s.u16_at(aabb, 0x22)? as usize;
                    s.plain_array(aabb, s.layout(0x24, 40), 2, 2, smodel_index_count)?;
                }
            }
        }
    }

    s.walk_stage = "gfx_world.cells";
    let cell = s.layout(sz::GFX_CELL, 72);
    let cells = s.plain_array(p, s.layout(0x4c, 112), 4, cell, cell_count)?;
    if let Some(cells_ptr) = cells {
        let portal = s.layout(sz::GFX_PORTAL, 80);
        for i in 0..cell_count {
            let row = cells_ptr.at(i * cell);
            let cell_portals = s.i32_at(row, 0x18)?.max(0) as usize;
            if let Some(portals) =
                s.plain_array(row, s.layout(0x1c, 32), 4, portal, cell_portals)?
            {
                for j in 0..cell_portals {
                    let portal_row = portals.at(j * portal);
                    let vertex_count = s.u8_at(portal_row, s.layout(0x22, 50))? as usize;
                    s.plain_array(portal_row, s.layout(0x1c, 40), 4, 12, vertex_count)?;
                }
            }
            let reflection_probe_count = s.u8_at(row, s.layout(0x20, 40))? as usize;
            s.plain_array(row, s.layout(0x24, 48), 1, 1, reflection_probe_count)?;
            let reflection_probe_ref_count = s.u8_at(row, s.layout(0x28, 56))? as usize;
            s.plain_array(row, s.layout(0x2c, 64), 1, 1, reflection_probe_ref_count)?;
        }
    }

    s.walk_stage = "gfx_world.draw";
    let draw = load_gfxworld_draw(s, links, p.at(s.layout(0x50, 120)))?;
    s.walk_stage = "gfx_world.light_grid";
    let light_grid = load_gfx_light_grid(s, p.at(s.layout(sz::GFX_WORLD_LIGHT_GRID_OFF, 288)))?;

    s.walk_stage = "gfx_world.brush_models";
    let brush_model_count = s.i32_at(p, s.layout(0xdc, 376))?.max(0) as usize;
    s.plain_array(
        p,
        s.layout(0xe0, 384),
        4,
        sz::GFX_BRUSH_MODEL,
        brush_model_count,
    )?;

    let mut bounds = [0u32; 6];
    for (i, word) in bounds.iter_mut().enumerate() {
        *word = s.f32_at(p, s.layout(0xe4, 392) + i * 4)?.to_bits();
    }

    let material_memory = s.layout(sz::MATERIAL_MEMORY, 16);
    let material_memory_count = s.i32_at(p, s.layout(0x100, 420))?.max(0) as usize;
    if let Some(memories) = s.plain_array(
        p,
        s.layout(0x104, 424),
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

    s.walk_stage = "gfx_world.sun";
    let sun = p.at(s.layout(0x108, 432));
    asset_ptr_at(s, links, AssetType::Material, sun.at(s.layout(4, 8)))?;
    asset_ptr_at(s, links, AssetType::Material, sun.at(s.layout(8, 16)))?;

    let mut outdoor_lookup = [0u32; 16];
    let lookup_off = s.layout(0x168, 544);
    for (i, word) in outdoor_lookup.iter_mut().enumerate() {
        *word = s.f32_at(p, lookup_off + i * 4)?.to_bits();
    }
    let outdoor_slot = p.at(s.layout(0x1a8, 608));
    asset_ptr_at(s, links, AssetType::Image, outdoor_slot)?;
    let outdoor_image = match s.ptr_at(outdoor_slot, 0)? {
        ZonePtr::Null => None,
        _ => Some(outdoor_slot),
    };

    s.walk_stage = "gfx_world.runtime";
    let dyn_dpvs = p.at(s.layout(0x240, 864));
    let dyn_model_count = s.u32_at(dyn_dpvs, 8)? as usize;
    let dyn_brush_count = s.u32_at(dyn_dpvs, 12)? as usize;

    runtime_array(
        s,
        p,
        s.layout(0x1ac, 616),
        4,
        4,
        cell_count * cell_count.div_ceil(32),
    )?;
    runtime_array(s, p, s.layout(0x1b0, 624), 4, 4, cell_count.div_ceil(32))?;
    runtime_array(s, p, s.layout(0x1b4, 632), 4, 6, dyn_model_count)?;
    runtime_array(s, p, s.layout(0x1b8, 640), 4, 4, dyn_brush_count)?;

    let non_sun_lights =
        primary_light_count.saturating_sub(sun_primary_light_count.saturating_add(1));
    runtime_array(s, p, s.layout(0x1bc, 648), 4, 4, non_sun_lights * 8192)?;
    runtime_array(
        s,
        p,
        s.layout(0x1c0, 656),
        4,
        4,
        dyn_model_count * non_sun_lights,
    )?;
    runtime_array(
        s,
        p,
        s.layout(0x1c4, 664),
        4,
        4,
        dyn_brush_count * non_sun_lights,
    )?;
    runtime_array(s, p, s.layout(0x1c8, 672), 1, 1, dyn_model_count)?;

    load_shadow_geometry(s, p, s.layout(0x1cc, 680), primary_light_count)?;

    s.walk_stage = "gfx_world.light_regions";
    let light_regions = load_light_regions(s, p, s.layout(0x1d0, 688), primary_light_count)?;

    s.walk_stage = "gfx_world.dpvs_static";
    let dpvs_static_off = s.layout(0x1d4, 696);
    let dpvs = load_gfx_dpvs_static(s, links, p.at(dpvs_static_off), surface_count)?;
    load_gfx_dpvs_dynamic(s, dyn_dpvs, cell_count)?;

    let hero_count = s.u32_at(p, s.layout(0x274, 948))? as usize;
    s.plain_array(
        p,
        s.layout(0x278, 952),
        4,
        sz::GFX_HERO_ONLY_LIGHT,
        hero_count,
    )?;

    s.pop()?;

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
    Ok(())
}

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

fastfile_iw4::impl_fastfile_gfxworld_loaders!(iw5);
