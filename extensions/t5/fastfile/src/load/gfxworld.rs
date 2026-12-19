use super::{AssetLinkSink, always_array, asset_ptr_at, runtime_array};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    GfxLightGridGeometry, GfxWorldGeometry, Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream,
};

type DrawOutput = (
    Option<Ptr>,
    Option<Ptr>,
    usize,
    usize,
    usize,
    [crate::GfxLightmapImages; crate::MAX_LIGHTMAP_PAGES],
    Option<Ptr>,
    usize,
    Option<Ptr>,
    usize,
);

type DpvsStaticOutput = (
    Option<Ptr>,
    Option<Ptr>,
    Option<Ptr>,
    Option<Ptr>,
    usize,
    usize,
    u32,
    u32,
    u32,
    u32,
    u32,
    u32,
);

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct GfxWorldFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::GFX_WORLD);
        plane_count: usize = s.i32_at(p, 8)?.max(0) as usize;
        node_count: usize = s.i32_at(p, 12)?.max(0) as usize;
        surface_count: usize = s.i32_at(p, 16)?.max(0) as usize;
        sky_surf_count: usize = s.i32_at(p, sz::GFX_WORLD_SKY_SURF_COUNT_OFF)?.max(0) as usize;
        sun_primary_light_index: usize = s.u32_at(p, sz::GFX_WORLD_SUN_PRIMARY_LIGHT_INDEX_OFF)? as usize;
        primary_light_count: usize = s.u32_at(p, sz::GFX_WORLD_PRIMARY_LIGHT_COUNT_OFF)? as usize;
        cull_group_count: usize = s.i32_at(p, sz::GFX_WORLD_CULL_GROUP_COUNT_OFF)?.max(0) as usize;
        corona_count: usize = s.u32_at(p, sz::GFX_WORLD_CORONA_COUNT_OFF)? as usize;
        shadow_map_volume_count: usize = s.u32_at(p, sz::GFX_WORLD_SHADOW_MAP_VOLUME_COUNT_OFF)? as usize;
        shadow_map_volume_plane_count: usize = s.u32_at(p, sz::GFX_WORLD_SHADOW_MAP_VOLUME_PLANE_COUNT_OFF)? as usize;
        exposure_volume_count: usize = s.u32_at(p, sz::GFX_WORLD_EXPOSURE_VOLUME_COUNT_OFF)? as usize;
        exposure_volume_plane_count: usize = s.u32_at(p, sz::GFX_WORLD_EXPOSURE_VOLUME_PLANE_COUNT_OFF)? as usize;
        model_count: usize = s.i32_at(p, sz::GFX_WORLD_MODEL_COUNT_OFF)?.max(0) as usize;
        material_memory_count: usize = s.i32_at(p, sz::GFX_WORLD_MATERIAL_MEMORY_COUNT_OFF)?.max(0) as usize;
        bounds: [u32; 6] = world_bounds(s, p)?;
        lod_chain_count: usize = s.u32_at(p, sz::GFX_WORLD_LOD_CHAIN_COUNT_OFF)? as usize;
        lod_info_count: usize = s.u32_at(p, sz::GFX_WORLD_LOD_INFO_COUNT_OFF)? as usize;
        lod_surface_count: usize = s.u32_at(p, sz::GFX_WORLD_LOD_SURFACE_COUNT_OFF)? as usize;
        num_occluders: usize = s.u32_at(p, sz::GFX_WORLD_NUM_OCCLUDERS_OFF)? as usize;
        num_outdoor_bounds: usize = s.u32_at(p, sz::GFX_WORLD_NUM_OUTDOOR_BOUNDS_OFF)? as usize;
        hero_light_count: usize = s.u32_at(p, sz::GFX_WORLD_HERO_LIGHT_COUNT_OFF)? as usize;
        hero_light_tree_count: usize = s.u32_at(p, sz::GFX_WORLD_HERO_LIGHT_TREE_COUNT_OFF)? as usize;
        sun_parse_exposure_bits: Option<u32> = s.f32_at(p, sz::GFX_WORLD_SUN_PARSE_EXPOSURE_OFF).ok().map(f32::to_bits);
        sun_parse_tree_scatter_intensity_bits: Option<u32> = s.f32_at(p, sz::GFX_WORLD_SUN_PARSE_TREE_SCATTER_INTENSITY_OFF).ok().map(f32::to_bits);
        sun_parse_tree_scatter_amount_bits: Option<u32> = s.f32_at(p, sz::GFX_WORLD_SUN_PARSE_TREE_SCATTER_AMOUNT_OFF).ok().map(f32::to_bits);
        dpvs_dyn: Ptr = p.at(sz::GFX_WORLD_DPVS_DYN_OFF);
        dyn_model_count: usize = s.u32_at(dpvs_dyn, 8)? as usize;
        dyn_brush_count: usize = s.u32_at(dpvs_dyn, 12)? as usize;
        non_sun: usize = primary_light_count.saturating_sub(sun_primary_light_index.saturating_add(1));
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[string(4)] _base_name: Option<Ptr>;
            #[custom(load_stream_info(s, p.at(sz::GFX_WORLD_STREAM_INFO_OFF))?)] _stream_info: ();
            #[custom(always_array(s, p.at(sz::GFX_WORLD_SKY_START_SURFS_OFF), 4, 4 * sky_surf_count)?)] sky_start_surfs: Option<Ptr>;
            #[custom({
                asset_ptr_at(s, links, AssetType::Image, p.at(sz::GFX_WORLD_SKY_IMAGE_OFF))?;
                Some(p.at(sz::GFX_WORLD_SKY_IMAGE_OFF))
            })] first_sky_image: Option<Ptr>;
            #[string(sz::GFX_WORLD_SKY_BOX_MODEL_OFF)] _sky_box_model_name: Option<Ptr>;
            #[custom(offset_ptr(s, p, sz::GFX_WORLD_SKY_BOX_MODEL_OFF)?)] sky_box_model: Option<Ptr>;
            #[custom(load_sun_light(s, links, p)?)] sun_light: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_CORONAS_OFF), 4, sz::GFX_LIGHT_CORONA * corona_count)?)] _coronas: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_SHADOW_MAP_VOLUMES_OFF), 4, sz::GFX_SHADOW_MAP_VOLUME * shadow_map_volume_count)?)] _shadow_map_volumes: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_SHADOW_MAP_VOLUME_PLANES_OFF), 4, sz::GFX_VOLUME_PLANE * shadow_map_volume_plane_count)?)] _shadow_map_volume_planes: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_EXPOSURE_VOLUMES_OFF), 4, sz::GFX_EXPOSURE_VOLUME * exposure_volume_count)?)] _exposure_volumes: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_EXPOSURE_VOLUME_PLANES_OFF), 4, sz::GFX_VOLUME_PLANE * exposure_volume_plane_count)?)] _exposure_volume_planes: Option<Ptr>;
            #[custom(load_dpvs_planes(s, p.at(sz::GFX_WORLD_DPVS_PLANES_OFF), plane_count, node_count)?)] cell_count: usize;
            #[custom(offset_ptr(s, p.at(sz::GFX_WORLD_DPVS_PLANES_OFF), 4)?)] planes: Option<Ptr>;
            #[custom(offset_ptr(s, p.at(sz::GFX_WORLD_DPVS_PLANES_OFF), 8)?)] nodes: Option<Ptr>;
            #[custom(load_cells(s, p.at(sz::GFX_WORLD_CELLS_OFF), cell_count)?)] cells: Option<Ptr>;
            #[custom(load_draw(s, links, p.at(sz::GFX_WORLD_DRAW_OFF))?)] draw: DrawOutput;
            #[custom(load_light_grid(s, p.at(sz::GFX_WORLD_LIGHT_GRID_OFF))?)] light_grid: GfxLightGridGeometry;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_MODELS_OFF), 4, sz::GFX_BRUSH_MODEL * model_count)?)] _models: Option<Ptr>;
            #[custom(load_material_memories(s, links, p, material_memory_count)?)] _material_memories: Option<Ptr>;
            #[custom(load_sun_flare(s, links, p)?)] _sun_flare: ();
            #[custom(asset_ptr_at(s, links, AssetType::Image, p.at(sz::GFX_WORLD_OUTDOOR_IMAGE_OFF))?)] _outdoor_image: ();
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_CELL_CASTER_BITS_OFF), 4, 4 * cell_count * cell_count.div_ceil(32))?)] _cell_caster_bits: Option<Ptr>;
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_SCENE_DYN_MODEL_OFF), 4, sz::GFX_SCENE_DYN_MODEL * dyn_model_count)?)] _scene_dyn_models: Option<Ptr>;
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_SCENE_DYN_BRUSH_OFF), 4, sz::GFX_SCENE_DYN_BRUSH * dyn_brush_count)?)] _scene_dyn_brushes: Option<Ptr>;
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_PRIMARY_LIGHT_ENTITY_SHADOW_VIS_OFF), 4, 4 * (non_sun << 13))?)] _primary_light_entity_shadow_vis: Option<Ptr>;
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_PRIMARY_LIGHT_DYN_ENT_SHADOW_VIS_OFF), 4, 4 * dyn_model_count * non_sun)?)] _primary_light_dyn_model_shadow_vis: Option<Ptr>;
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_PRIMARY_LIGHT_DYN_ENT_SHADOW_VIS_OFF + 4), 4, 4 * dyn_brush_count * non_sun)?)] _primary_light_dyn_brush_shadow_vis: Option<Ptr>;
            #[custom(runtime_array(s, p.at(sz::GFX_WORLD_NON_SUN_PRIMARY_LIGHT_FOR_MODEL_DYN_ENT_OFF), 1, dyn_model_count)?)] _non_sun_primary_light_for_model_dyn_ent: Option<Ptr>;
            #[custom(load_shadow_geometries(s, p, primary_light_count)?)] _shadow_geometries: Option<Ptr>;
            #[custom(load_light_regions(s, p, primary_light_count)?)] _light_regions: Option<Ptr>;
            #[custom(load_dpvs_static(s, links, p.at(sz::GFX_WORLD_DPVS_OFF), surface_count, cull_group_count)?)] dpvs_static: DpvsStaticOutput;
            #[custom(load_dpvs_dynamic(s, dpvs_dyn, cell_count)?)] _dpvs_dynamic: ();
            #[custom(always_array(s, p.at(sz::GFX_WORLD_LOD_CHAINS_OFF), 4, sz::GFX_WORLD_LOD_CHAIN * lod_chain_count)?)] _lod_chains: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_LOD_INFOS_OFF), 4, sz::GFX_WORLD_LOD_INFO * lod_info_count)?)] _lod_infos: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_LOD_SURFACES_OFF), 4, 4 * lod_surface_count)?)] _lod_surfaces: Option<Ptr>;
            #[custom(load_water_buffers(s, p)?)] _water_buffers: ();
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(sz::GFX_WORLD_WATER_MATERIAL_OFF))?)] _water_material: ();
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(sz::GFX_WORLD_CORONA_MATERIAL_OFF))?)] _corona_material: ();
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(sz::GFX_WORLD_ROPE_MATERIAL_OFF))?)] _rope_material: ();
            #[custom(always_array(s, p.at(sz::GFX_WORLD_OCCLUDERS_OFF), 4, sz::OCCLUDER * num_occluders)?)] _occluders: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_OUTDOOR_BOUNDS_OFF), 4, sz::GFX_OUTDOOR_BOUNDS * num_outdoor_bounds)?)] _outdoor_bounds: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_HERO_LIGHTS_OFF), 4, sz::GFX_HERO_LIGHT * hero_light_count)?)] _hero_lights: Option<Ptr>;
            #[custom(always_array(s, p.at(sz::GFX_WORLD_HERO_LIGHT_TREE_OFF), 4, sz::GFX_HERO_LIGHT_TREE * hero_light_tree_count)?)] _hero_light_tree: Option<Ptr>;
        }
    }
}

pub(super) fn load_gfxworld(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    let fields = GfxWorldFields::read(s, links)?;
    let p = fields.parent;
    let (
        vertices,
        indices,
        vertex_count,
        index_count,
        lightmap_count,
        lightmaps,
        reflection_probes,
        reflection_probe_count,
        vertex_layer,
        vertex_layer_size,
    ) = fields.draw;
    let (
        surfaces,
        sorted_surf_index,
        smodel_insts,
        smodel_draw_insts,
        smodel_count,
        static_surface_count,
        lit_surfs_begin,
        lit_surfs_end,
        decal_surfs_begin,
        decal_surfs_end,
        emissive_surfs_begin,
        emissive_surfs_end,
    ) = fields.dpvs_static;
    s.record_gfx_world(GfxWorldGeometry {
        bounds: Some(fields.bounds),
        terrain_scorch_images: Some(p.at(sz::GFX_WORLD_DRAW_OFF + 0x20)),
        vertices,
        vertex_count,
        vertex_layer,
        vertex_layer_size,
        indices,
        index_count,
        surfaces,
        surface_count: fields.surface_count,
        lightmap_count,
        lightmaps,
        first_sky_image: fields.first_sky_image,
        sky_surf_count: fields.sky_surf_count,
        sky_start_surfs: fields.sky_start_surfs,
        sky_box_model: fields.sky_box_model,
        sun_light: fields.sun_light,
        reflection_probes,
        reflection_probe_count,
        sun_primary_light_index: fields.sun_primary_light_index,
        sun_parse_exposure_bits: fields.sun_parse_exposure_bits,
        sky_dynamic_intensity_bits: Some([
            s.u32_at(p, 0x130)?,
            s.u32_at(p, 0x134)?,
            s.u32_at(p, 0x138)?,
            s.u32_at(p, 0x13c)?,
        ]),
        sun_parse_tree_scatter_intensity_bits: fields.sun_parse_tree_scatter_intensity_bits,
        sun_parse_tree_scatter_amount_bits: fields.sun_parse_tree_scatter_amount_bits,
        exposure_volume_count: fields.exposure_volume_count,
        light_grid: fields.light_grid,
        cell_count: fields.cell_count,
        plane_count: fields.plane_count,
        node_count: fields.node_count,
        smodel_count,
        static_surface_count,
        lit_surfs_begin,
        lit_surfs_end,
        decal_surfs_begin,
        decal_surfs_end,
        emissive_surfs_begin,
        emissive_surfs_end,
        planes: fields.planes,
        nodes: fields.nodes,
        cells: fields.cells,
        sorted_surf_index,
        smodel_insts,
        smodel_draw_insts,
        dpvs_static: Some(p.at(sz::GFX_WORLD_DPVS_OFF)),
    });
    Ok(())
}

fn world_bounds(s: &ZoneStream<'_>, p: Ptr) -> Result<[u32; 6]> {
    let mut bounds = [0; 6];
    for i in 0..3 {
        let min = s.f32_at(p, sz::GFX_WORLD_MINS_OFF + i * 4)?;
        let max = s.f32_at(p, sz::GFX_WORLD_MINS_OFF + 12 + i * 4)?;
        bounds[i] = ((min + max) * 0.5).to_bits();
        bounds[i + 3] = ((max - min) * 0.5).to_bits();
    }
    Ok(bounds)
}

fn offset_ptr(s: &ZoneStream<'_>, p: Ptr, offset: usize) -> Result<Option<Ptr>> {
    Ok(match s.ptr_at(p, offset)? {
        crate::ZonePtr::Offset(ptr) => Some(ptr),
        _ => None,
    })
}

fn load_sun_light(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<Option<Ptr>> {
    let slot = p.at(sz::GFX_WORLD_SUN_LIGHT_OFF);
    if s.begin_body(slot)? {
        let light = s.alloc_load(16, sz::GFX_LIGHT)?;
        s.fixup_slot(slot, light)?;
        asset_ptr_at(
            s,
            links,
            AssetType::LightDef,
            light.at(sz::GFX_LIGHT_DEF_OFF),
        )?;
    }
    offset_ptr(s, p, sz::GFX_WORLD_SUN_LIGHT_OFF)
}

fn load_cells(s: &mut ZoneStream<'_>, slot: Ptr, count: usize) -> Result<Option<Ptr>> {
    let cells = always_array(s, slot, 4, sz::GFX_CELL * count)?;
    if let Some(cells) = cells {
        for i in 0..count {
            load_cell(s, cells.at(i * sz::GFX_CELL))?;
        }
    }
    Ok(cells)
}

fn load_material_memories(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    count: usize,
) -> Result<Option<Ptr>> {
    let memories = always_array(
        s,
        p.at(sz::GFX_WORLD_MATERIAL_MEMORY_OFF),
        4,
        sz::MATERIAL_MEMORY * count,
    )?;
    if let Some(memories) = memories {
        for i in 0..count {
            asset_ptr_at(
                s,
                links,
                AssetType::Material,
                memories.at(i * sz::MATERIAL_MEMORY),
            )?;
        }
    }
    Ok(memories)
}

fn load_sun_flare(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    let sun = p.at(sz::GFX_WORLD_SUN_OFF);
    asset_ptr_at(
        s,
        links,
        AssetType::Material,
        sun.at(sz::SUNFLARE_SPRITE_MATERIAL_OFF),
    )?;
    asset_ptr_at(
        s,
        links,
        AssetType::Material,
        sun.at(sz::SUNFLARE_FLARE_MATERIAL_OFF),
    )
}

fn load_shadow_geometries(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let shadows = always_array(
        s,
        p.at(sz::GFX_WORLD_SHADOW_GEOM_OFF),
        4,
        sz::GFX_SHADOW_GEOMETRY * count,
    )?;
    if let Some(shadows) = shadows {
        for i in 0..count {
            let shadow = shadows.at(i * sz::GFX_SHADOW_GEOMETRY);
            let surface_count = s.u16_at(shadow, 0)? as usize;
            let smodel_count = s.u16_at(shadow, 2)? as usize;
            always_array(s, shadow.at(4), 2, 2 * surface_count)?;
            always_array(s, shadow.at(8), 2, 2 * smodel_count)?;
        }
    }
    Ok(shadows)
}

fn load_light_regions(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<Option<Ptr>> {
    let regions = always_array(
        s,
        p.at(sz::GFX_WORLD_LIGHT_REGION_OFF),
        4,
        sz::GFX_LIGHT_REGION * count,
    )?;
    if let Some(regions) = regions {
        for i in 0..count {
            load_light_region(s, regions.at(i * sz::GFX_LIGHT_REGION))?;
        }
    }
    Ok(regions)
}

fn load_water_buffers(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    let water = p.at(sz::GFX_WORLD_WATER_BUFFERS_OFF);
    for i in 0..2 {
        let buffer = water.at(i * sz::GFX_WATER_BUFFER);
        let size = s.u32_at(buffer, 0)? as usize;
        always_array(s, buffer.at(4), 4, size)?;
    }
    Ok(())
}

fn load_stream_info(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    let aabb_tree_count = s.i32_at(p, 0)?.max(0) as usize;
    let leaf_ref_count = s.i32_at(p, 8)?.max(0) as usize;
    always_array(s, p.at(4), 4, sz::GFX_STREAMING_AABB_TREE * aabb_tree_count)?;
    always_array(s, p.at(12), 4, 4 * leaf_ref_count)?;
    Ok(())
}

fn load_dpvs_planes(
    s: &mut ZoneStream<'_>,
    p: Ptr,
    plane_count: usize,
    node_count: usize,
) -> Result<usize> {
    let cell_count = s.i32_at(p, 0)?.max(0) as usize;

    if s.begin_body(p.at(4))? {
        let planes = s.alloc_load(4, sz::CPLANE * plane_count)?;
        s.fixup_slot(p.at(4), planes)?;
    }
    always_array(s, p.at(8), 2, 2 * node_count)?;

    runtime_array(s, p.at(12), 4, 4 * (cell_count << 9))?;
    Ok(cell_count)
}

fn load_cell(s: &mut ZoneStream<'_>, cell: Ptr) -> Result<()> {
    let aabb_tree_count = s.i32_at(cell, 0x18)?.max(0) as usize;
    let portal_count = s.i32_at(cell, 0x20)?.max(0) as usize;
    let cull_group_count = s.i32_at(cell, 0x28)?.max(0) as usize;
    let reflection_probe_count = s.u8_at(cell, 0x30)? as usize;

    if let Some(trees) = always_array(s, cell.at(0x1c), 4, sz::GFX_AABB_TREE * aabb_tree_count)? {
        for i in 0..aabb_tree_count {
            load_aabb_tree(s, trees.at(i * sz::GFX_AABB_TREE))?;
        }
    }

    if let Some(portals) = always_array(s, cell.at(0x24), 4, sz::GFX_PORTAL * portal_count)? {
        for i in 0..portal_count {
            load_portal(s, portals.at(i * sz::GFX_PORTAL))?;
        }
    }

    always_array(s, cell.at(0x2c), 4, 4 * cull_group_count)?;
    always_array(s, cell.at(0x34), 1, reflection_probe_count)?;
    Ok(())
}

fn load_aabb_tree(s: &mut ZoneStream<'_>, aabb: Ptr) -> Result<()> {
    let smodel_index_count = s.u16_at(aabb, sz::GFX_AABB_TREE_SMODEL_INDEX_COUNT_OFF)? as usize;

    if s.begin_body(aabb.at(sz::GFX_AABB_TREE_SMODEL_INDEXES_OFF))? {
        let idx = s.alloc_load(2, 2 * smodel_index_count)?;
        s.fixup_slot(aabb.at(sz::GFX_AABB_TREE_SMODEL_INDEXES_OFF), idx)?;
    }
    Ok(())
}

fn load_portal(s: &mut ZoneStream<'_>, portal: Ptr) -> Result<()> {
    if s.begin_body(portal.at(sz::GFX_PORTAL_CELL_OFF))? {
        let cell = s.alloc_load(4, sz::GFX_CELL)?;
        s.fixup_slot(portal.at(sz::GFX_PORTAL_CELL_OFF), cell)?;
        load_cell(s, cell)?;
    }
    let vertex_count = s.u8_at(portal, sz::GFX_PORTAL_VERTEX_COUNT_OFF)? as usize;
    always_array(
        s,
        portal.at(sz::GFX_PORTAL_VERTICES_OFF),
        4,
        12 * vertex_count,
    )?;
    Ok(())
}

fn load_draw(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<DrawOutput> {
    let probe_count = s.u32_at(p, 0)? as usize;
    let lightmap_count = s.i32_at(p, 0x0c)?.max(0) as usize;
    let vertex_count = s.u32_at(p, 0x9c)? as usize;
    let vertex_layer_data_size = s.u32_at(p, 0xa8)? as usize;
    let index_count = s.i32_at(p, 0xb8)?.max(0) as usize;

    let reflection_probes = if let Some(probes) =
        always_array(s, p.at(4), 4, sz::GFX_REFLECTION_PROBE * probe_count)?
    {
        for i in 0..probe_count {
            load_reflection_probe(s, links, probes.at(i * sz::GFX_REFLECTION_PROBE))?;
        }
        Some(probes)
    } else {
        None
    };
    runtime_array(s, p.at(8), 4, 4 * probe_count)?;

    let mut lightmaps = [crate::GfxLightmapImages::default(); crate::MAX_LIGHTMAP_PAGES];
    if let Some(rows) = always_array(s, p.at(0x10), 4, sz::GFX_LIGHTMAP_ARRAY * lightmap_count)? {
        for i in 0..lightmap_count {
            let lm = rows.at(i * sz::GFX_LIGHTMAP_ARRAY);
            let serial = s.image_serial();
            asset_ptr_at(s, links, AssetType::Image, lm.at(0))?;
            if s.image_serial() != serial
                && let Some(page) = lightmaps.get_mut(i)
            {
                page.primary = s.latest_image();
            }
            let serial = s.image_serial();
            asset_ptr_at(s, links, AssetType::Image, lm.at(4))?;
            if s.image_serial() != serial
                && let Some(page) = lightmaps.get_mut(i)
            {
                page.secondary = s.latest_image();
            }
            let serial = s.image_serial();
            asset_ptr_at(s, links, AssetType::Image, lm.at(8))?;
            if s.image_serial() != serial
                && let Some(page) = lightmaps.get_mut(i)
            {
                page.secondary_b = s.latest_image();
            }
        }
    }
    runtime_array(s, p.at(0x14), 4, 4 * lightmap_count)?;
    runtime_array(s, p.at(0x18), 4, 4 * lightmap_count)?;
    runtime_array(s, p.at(0x1c), 4, 4 * lightmap_count)?;

    for i in 0..31 {
        asset_ptr_at(s, links, AssetType::Image, p.at(0x20 + i * 4))?;
    }

    let vd = p.at(0xa0);
    let vertices = always_array(s, vd.at(0), 4, sz::GFX_WORLD_VERTEX * vertex_count)?;
    let vld = p.at(0xac);
    let vertex_layer = always_array(s, vld.at(0), 1, vertex_layer_data_size)?;

    let indices = always_array(s, p.at(0xbc), 2, 2 * index_count)?;
    Ok((
        vertices,
        indices,
        vertex_count,
        index_count,
        lightmap_count,
        lightmaps,
        reflection_probes,
        probe_count,
        vertex_layer,
        vertex_layer_data_size,
    ))
}

fn load_reflection_probe(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<()> {
    asset_ptr_at(
        s,
        links,
        AssetType::Image,
        p.at(sz::GFX_REFLECTION_PROBE_IMAGE_OFF),
    )?;
    let volume_count = s.u32_at(p, sz::GFX_REFLECTION_PROBE_VOLUME_COUNT_OFF)? as usize;
    always_array(
        s,
        p.at(sz::GFX_REFLECTION_PROBE_VOLUMES_OFF),
        4,
        sz::GFX_REFLECTION_PROBE_VOLUME_DATA * volume_count,
    )?;
    Ok(())
}

fn load_light_grid(s: &mut ZoneStream<'_>, p: Ptr) -> Result<GfxLightGridGeometry> {
    let has_light_regions = s.u8_at(p, 0)? != 0;
    let sun_primary_light_index = s.u32_at(p, 4)?;
    let mins = [s.u16_at(p, 8)?, s.u16_at(p, 10)?, s.u16_at(p, 12)?];
    let maxs = [s.u16_at(p, 14)?, s.u16_at(p, 16)?, s.u16_at(p, 18)?];
    let row_axis = s.u32_at(p, 0x14)?;
    let col_axis = s.u32_at(p, 0x18)?;
    let rows = match (mins.get(row_axis as usize), maxs.get(row_axis as usize)) {
        (Some(&lo), Some(&hi)) => usize::from(hi).saturating_sub(usize::from(lo)) + 1,
        _ => 0,
    };
    let row_data_start = always_array(s, p.at(0x1c), 2, 2 * rows)?;

    let raw_size = s.u32_at(p, 0x20)? as usize;
    let raw_row_data = always_array(s, p.at(0x24), 1, raw_size)?;

    let entry_count = s.u32_at(p, 0x28)? as usize;
    let entries = always_array(s, p.at(0x2c), 4, 4 * entry_count)?;

    let color_count = s.u32_at(p, 0x30)? as usize;
    let colors = always_array(s, p.at(0x34), 4, sz::GFX_LIGHT_GRID_COLORS * color_count)?;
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
    })
}

fn load_light_region(s: &mut ZoneStream<'_>, region: Ptr) -> Result<()> {
    let hull_count = s.u32_at(region, 0)? as usize;
    if let Some(hulls) = always_array(s, region.at(4), 4, sz::GFX_LIGHT_REGION_HULL * hull_count)? {
        for i in 0..hull_count {
            let hull = hulls.at(i * sz::GFX_LIGHT_REGION_HULL);
            let axis_count = s.u32_at(hull, 72)? as usize;
            always_array(s, hull.at(76), 4, sz::GFX_LIGHT_REGION_AXIS * axis_count)?;
        }
    }
    Ok(())
}

fn load_dpvs_static(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    surface_count: usize,
    cull_group_count: usize,
) -> Result<DpvsStaticOutput> {
    let smodel_count = s.u32_at(p, 0)? as usize;
    let static_surface_count = s.u32_at(p, 8)? as usize;
    let lit_surfs_begin = s.u32_at(p, 0x0c)?;
    let lit_surfs_end = s.u32_at(p, 0x10)?;
    let decal_surfs_begin = s.u32_at(p, 0x14)?;
    let decal_surfs_end = s.u32_at(p, 0x18)?;
    let emissive_surfs_begin = s.u32_at(p, 0x1c)?;
    let emissive_surfs_end = s.u32_at(p, 0x20)?;
    let smodel_vis_data_count = s.u32_at(p, 0x24)? as usize;
    let surface_vis_data_count = s.u32_at(p, 0x28)? as usize;

    for field in [0x2cusize, 0x30, 0x34] {
        runtime_array(s, p.at(field), 1, smodel_count)?;
    }
    for field in [0x38usize, 0x3c, 0x40] {
        runtime_array(s, p.at(field), 1, static_surface_count)?;
    }
    runtime_array(s, p.at(0x44), 1, smodel_count)?;
    runtime_array(s, p.at(0x48), 1, static_surface_count)?;

    runtime_array(s, p.at(0x4c), 128, 4 * 2 * smodel_vis_data_count)?;

    let sorted = always_array(s, p.at(0x50), 2, 2 * static_surface_count)?;
    let smodel_insts = always_array(s, p.at(0x54), 4, sz::GFX_STATIC_MODEL_INST * smodel_count)?;

    let mut surfaces = None;
    if let Some(surfs) = always_array(s, p.at(0x58), 16, sz::GFX_SURFACE * surface_count)? {
        surfaces = Some(surfs);
        for i in 0..surface_count {
            asset_ptr_at(
                s,
                links,
                AssetType::Material,
                surfs.at(i * sz::GFX_SURFACE + sz::GFX_SURFACE_MATERIAL_OFF),
            )?;
        }
    }

    always_array(s, p.at(0x5c), 4, sz::GFX_CULL_GROUP * cull_group_count)?;

    let mut smodel_draw_insts = None;
    if let Some(insts) = always_array(
        s,
        p.at(0x60),
        4,
        sz::GFX_STATIC_MODEL_DRAW_INST * smodel_count,
    )? {
        smodel_draw_insts = Some(insts);
        for i in 0..smodel_count {
            asset_ptr_at(
                s,
                links,
                AssetType::XModel,
                insts
                    .at(i * sz::GFX_STATIC_MODEL_DRAW_INST
                        + sz::GFX_STATIC_MODEL_DRAW_INST_MODEL_OFF),
            )?;
        }
    }

    runtime_array(s, p.at(0x64), 4, sz::GFX_DRAW_SURF * static_surface_count)?;
    runtime_array(s, p.at(0x68), 128, 4 * surface_vis_data_count)?;
    Ok((
        surfaces,
        sorted,
        smodel_insts,
        smodel_draw_insts,
        smodel_count,
        static_surface_count,
        lit_surfs_begin,
        lit_surfs_end,
        decal_surfs_begin,
        decal_surfs_end,
        emissive_surfs_begin,
        emissive_surfs_end,
    ))
}

fn load_dpvs_dynamic(s: &mut ZoneStream<'_>, p: Ptr, cell_count: usize) -> Result<()> {
    for ty in 0..2 {
        let words = s.u32_at(p, ty * 4)? as usize;
        runtime_array(s, p.at(0x10 + ty * 4), 4, 4 * words * cell_count)?;
        for vis in 0..3 {
            runtime_array(s, p.at(0x18 + (ty * 3 + vis) * 4), 16, 32 * words)?;
        }
    }
    Ok(())
}
