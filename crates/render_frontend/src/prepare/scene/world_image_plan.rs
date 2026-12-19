//! Frontend-only material reachability and priority planning.
use super::world::WorldScene;
use render_gpu::resources::world_images::WorldImagePlan;
use std::collections::HashSet;
use std::sync::Arc;

pub(crate) fn take_world_image_plan(scene: &mut WorldScene) -> WorldImagePlan {
    let mut pipeline_world_materials = Arc::new(
        scene
            .batches
            .iter()
            .filter_map(|batch| batch.material)
            .filter_map(|id| {
                scene
                    .runtime_material_catalog
                    .derived(id)
                    .map(|material| material.asset_id.0)
            })
            .collect(),
    );
    let pipeline_smodel_materials = Arc::new(
        scene
            .static_model_meshes
            .iter()
            .chain(scene.sky_models.iter())
            .flat_map(|mesh| mesh.surface_materials())
            .flatten()
            .filter_map(|id| {
                scene
                    .runtime_material_catalog
                    .derived(id)
                    .map(|material| material.asset_id.0)
            })
            .collect(),
    );
    let exact_images = std::mem::take(&mut scene.exact_material_images);
    let exact_common = std::mem::take(&mut scene.exact_material_common);
    let exact_variants = std::mem::take(&mut scene.exact_material_variants);
    let mut reachable_exact =
        reachable_exact_image_slots(&scene.runtime_material_catalog, &scene.exact_material_names);
    let mut priority_exact = priority_exact_image_slots(
        &scene.runtime_material_catalog,
        &scene.exact_material_names,
        &exact_common[..exact_common.len().min(exact_images.len())],
        &pipeline_world_materials,
        &pipeline_smodel_materials,
    );
    for slot in scene
        .primary_light_attenuation
        .iter()
        .filter_map(|light| light.image)
        .chain(
            scene
                .dynamic_light
                .and_then(|light| light.attenuation.image),
        )
        .chain(scene.outdoor_image)
    {
        reachable_exact.insert(slot);
        priority_exact.insert(slot);
    }
    if let Some(sun) = scene.sun_effects {
        for slot in sun.sprite_image.into_iter().chain(sun.flare_image) {
            reachable_exact.insert(slot);
            priority_exact.insert(slot);
        }
        pipeline_world_materials = Arc::new({
            let mut set = (*pipeline_world_materials).clone();
            for material in [sun.sprite_material, sun.flare_material]
                .into_iter()
                .flatten()
            {
                if let Ok(id) = u16::try_from(material) {
                    set.insert(id);
                }
            }
            set
        });
    }
    WorldImagePlan {
        pipeline_world_materials,
        pipeline_smodel_materials,
        exact_images,
        exact_common,
        exact_variants,
        common_profile_id: scene.common_profile_id,
        reachable_exact,
        priority_exact,
        probes: std::mem::take(&mut scene.reflection_probes),
        lightmaps: std::mem::take(&mut scene.lightmaps),
    }
}

fn reachable_exact_image_slots(
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    names: &[String],
) -> HashSet<u32> {
    let mut ids = HashSet::new();
    for (index, name) in names.iter().enumerate() {
        if name.starts_with('$') {
            ids.insert(index as u32);
        }
    }
    for material in &catalog.parts().materials {
        for (_, texture) in &material.textures {
            if let Some(binding) = texture {
                ids.insert(binding.image.0);
            }
        }
    }
    if ids.is_empty() {
        ids.extend(0..names.len() as u32);
    }
    ids
}

/// Slots needed immediately for map load: all map-local textures, system `$`
/// textures, world/smodel/sky materials, and all non-`mc/` (2D/UI/HUD/FX/wc)
/// materials. Only `exact_common` textures exclusively referenced by `mc/`
/// (unequipped dynamic weapons, viewmodels, character skins) are deferred for
/// on-demand GPU upload.
fn priority_exact_image_slots(
    catalog: &crate::assemble::drawsurf::RuntimeMaterialCatalog,
    names: &[String],
    exact_common: &[bool],
    world_materials: &HashSet<u16>,
    smodel_materials: &HashSet<u16>,
) -> HashSet<u32> {
    let mut ids = HashSet::new();
    for (index, name) in names.iter().enumerate() {
        if name.starts_with('$') || !exact_common.get(index).copied().unwrap_or(false) {
            ids.insert(index as u32);
        }
    }
    for material in &catalog.parts().materials {
        let is_priority_mat = world_materials.contains(&material.asset_id.0)
            || smodel_materials.contains(&material.asset_id.0)
            || !material.name.starts_with("mc/");
        if !is_priority_mat {
            continue;
        }
        for (_, texture) in &material.textures {
            if let Some(binding) = texture {
                ids.insert(binding.image.0);
            }
        }
    }
    ids
}
