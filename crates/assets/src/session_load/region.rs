use super::*;
use asset_world::{
    WorldRegion,
    world_draw::{WorldSurfaceStreams, WorldVertexStreams, make_nonempty_material_batches},
};

pub(super) fn load_scene_world(
    path: &Path,
    image: &asset_transport::ZoneImage,
    progress: &LoadProgress,
    material_seed: MaterialCatalog,
    visions: &crate::FilmVisionCatalog,
    region: Option<WorldRegion>,
    keep_sky: bool,
) -> Result<LoadedWorld, String> {
    let lane = lane(image.game)
        .ok_or_else(|| format!("scene world lane missing: {}", image.game.as_str()))?;
    if let Some(region) = region
        && lane.game() == asset_core::FamilyId::IW4
    {
        return Ok(lane.load_world_region(path, image, progress, material_seed, visions, region));
    }

    let mut loaded = lane.load_world(
        path,
        image,
        progress,
        Default::default(),
        material_seed,
        visions,
    );
    if let Some(region) = region
        && !progress.is_canceled()
    {
        restrict(&mut loaded, region, keep_sky)?;
    }
    Ok(loaded)
}

fn restrict(loaded: &mut LoadedWorld, region: WorldRegion, keep_sky: bool) -> Result<(), String> {
    let clip = loaded
        .collision
        .as_mut()
        .ok_or("region world has no collision")?;
    asset_world::crop_collision(clip, region)?;
    let world = &mut loaded.world;
    let draw = world.draw.as_mut().ok_or("region world has no draw")?;
    restrict_surfaces(draw, &loaded.materials, region, keep_sky)?;

    for (slot, placement) in world.static_model_instances.iter_mut().enumerate() {
        let Some(model) = placement else { continue };
        let keep = draw.dpvs.smodel_bounds.get(slot).map_or_else(
            || region.contains(model.origin),
            |bounds| region.intersects(bounds.mins(), bounds.maxs()),
        );
        if !keep {
            *placement = None;
        }
    }
    world.smodel_lighting_samples.retain(|sample| {
        world
            .static_model_instances
            .get(sample.authored_slot)
            .is_some_and(Option::is_some)
    });
    world
        .script_model_instances
        .retain(|instance| region.contains(instance.transform.translation.to_array()));
    world
        .script_brush_models
        .retain(|instance| region.contains(instance.origin));
    world
        .dyn_ents
        .models
        .retain(|row| region.contains(row.origin));
    world
        .dyn_ents
        .brushes
        .retain(|row| region.contains(row.origin));
    world.min = region.min;
    world.max = region.max;

    let report = format!(
        "world region {:?}..{:?}: {} triangles, {} placed models, {} collision brushes",
        region.min,
        region.max,
        draw.stats.triangles,
        world.static_model_instances.iter().flatten().count(),
        clip.brushes.len(),
    );
    diag::info!(World, "{report}");
    loaded.report.push(report);
    Ok(())
}

fn restrict_surfaces(
    draw: &mut WorldDraw,
    materials: &MaterialCatalog,
    region: WorldRegion,
    keep_sky: bool,
) -> Result<(), String> {
    // Brush model triangles are model-local. Their placed instances decide if
    // they stay; surface slots and DPVS IDs retain their native identities.
    let mut submodel = vec![false; draw.surface_index_ranges.len()];
    for model in draw.brush_models.iter().skip(1) {
        let begin = usize::from(model.start_surf).min(submodel.len());
        let end = (begin + usize::from(model.surface_count)).min(submodel.len());
        submodel[begin..end].fill(true);
    }

    let indices = std::mem::take(&mut draw.packed_indices);
    for (surface, range) in draw.surface_index_ranges.iter_mut().enumerate() {
        let (start, count) = *range;
        let new_start = draw.packed_indices.len() as u32;
        let material = draw.surface_materials[surface].and_then(|id| materials.materials.get(id));
        let sky = material.is_some_and(|material| material.is_sky());
        if !sky || keep_sky {
            for triangle in indices[start as usize..(start + count) as usize]
                .as_chunks::<3>()
                .0
            {
                if sky
                    || submodel[surface]
                    || intersects_triangle(region, &draw.positions, triangle)
                {
                    draw.packed_indices.extend_from_slice(triangle);
                }
            }
        }
        let new_count = draw.packed_indices.len() as u32 - new_start;
        *range = (new_start, new_count);
        if let Some(fields) = draw.surface_draw_fields.get_mut(surface) {
            fields.base_index = new_start;
            fields.tri_count = (new_count / 3) as u16;
        }
    }
    if draw.packed_indices.is_empty() {
        return Err("region selects no world triangles".into());
    }
    (draw.batches, draw.surface_batch_ranges) = make_nonempty_material_batches(
        WorldVertexStreams {
            positions: &draw.positions,
            normals: &draw.normals,
            tangents: &draw.tangents,
            colors: &draw.colors,
            texture_uvs: &draw.texture_uvs,
            lightmap_uvs: &draw.lightmap_uvs,
        },
        &draw.packed_indices,
        WorldSurfaceStreams {
            index_ranges: &draw.surface_index_ranges,
            materials: &draw.surface_materials,
            lightmapped: &draw.surface_lightmapped,
            lightmap_indices: &draw.surface_lightmap_indices,
            primary_lights: &draw.surface_primary_lights,
            reflection_probes: &draw.surface_reflection_probes,
        },
    );
    draw.stats.triangles = draw.packed_indices.len() / 3;
    draw.stats.surfaces = draw
        .surface_index_ranges
        .iter()
        .filter(|(_, count)| *count != 0)
        .count();
    Ok(())
}

fn intersects_triangle(region: WorldRegion, positions: &[[f32; 3]], triangle: &[u32]) -> bool {
    let [a, b, c] = [triangle[0], triangle[1], triangle[2]].map(|index| positions[index as usize]);
    region.intersects(
        std::array::from_fn(|i| a[i].min(b[i]).min(c[i])),
        std::array::from_fn(|i| a[i].max(b[i]).max(c[i])),
    )
}
