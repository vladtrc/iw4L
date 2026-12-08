use crate::{MapXModelCatalog, link_model_placements};
use asset_material::MaterialCatalog;
use asset_world::{
    MapXModelAssetKey, MapXModelSceneAsset, PreparedMapModels, StaticModelDrawError,
    StaticModelPlacement, build_static_model_instances, build_xmodel_mesh, flag_descriptors,
    map_script_structs, script_brush_model_placements, script_model_placements,
};
use fastfile_iw4::{Ptr, ZoneStream};

impl MapXModelCatalog {
    pub(crate) fn capture(
        &mut self,
        stream: &ZoneStream<'_>,
        materials: &MaterialCatalog,
        slot: Ptr,
        insert_slot: Option<Ptr>,
        strings: &fastfile_iw4::ScriptStrings,
        phys_presets: &asset_world::PhysPresetCatalog,
    ) {
        let Some(geometry) = stream.xmodel() else {
            self.note_failed_mesh();
            return;
        };
        self.capture_geometry(
            stream,
            materials,
            slot,
            insert_slot,
            strings,
            phys_presets,
            geometry,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn capture_geometry(
        &mut self,
        stream: &ZoneStream<'_>,
        materials: &MaterialCatalog,
        slot: Ptr,
        insert_slot: Option<Ptr>,
        strings: &fastfile_iw4::ScriptStrings,
        phys_presets: &asset_world::PhysPresetCatalog,
        geometry: fastfile_iw4::XModelGeometry,
    ) {
        let slot_live = geometry.phys_preset.is_some();
        let named = geometry
            .phys_preset
            .and_then(|preset_slot| phys_presets.at_slot(preset_slot))
            .is_some();
        self.note_xmodel_phys_preset(slot_live, named);
        let Some(name) = geometry.name.and_then(|p| stream.cstr(p).ok()) else {
            self.note_failed_mesh();
            return;
        };
        let scene_key = MapXModelAssetKey(name.to_owned());
        let scene_asset = asset_model::capture_xmodel_skel_with_shared(
            stream,
            strings,
            geometry,
            Some(materials),
            &self.shared_surfaces,
        )
        .map(|skel| MapXModelSceneAsset::Captured {
            family: asset_core::FamilyId::IW4,
            skel: std::sync::Arc::new(skel),
        })
        .unwrap_or(MapXModelSceneAsset::Unavailable {
            reason: "IW4 XModel scene skeleton capture failed".to_owned(),
        });
        self.insert_scene_asset(scene_key, scene_asset);
        let Ok(mesh) = build_xmodel_mesh(stream, geometry, Some(materials)) else {
            self.note_failed_mesh();
            return;
        };
        self.insert_mesh(mesh, slot, insert_slot.map(Into::into));
    }
}
pub(crate) fn build_static_model_draw(
    stream: &ZoneStream<'_>,
    geometry: fastfile_iw4::GfxWorldGeometry,
    catalog: MapXModelCatalog,
) -> PreparedMapModels {
    let placements = build_static_model_instances(stream, geometry).map_err(|_| {
        StaticModelDrawError::InstancesUnavailable {
            smodel_count: geometry.smodel_count,
        }
    });
    let scripts = script_model_placements(stream);
    let brushes = script_brush_model_placements(stream);
    let descriptors = flag_descriptors(stream);
    let structs = map_script_structs(stream);
    link_model_placements(
        placements,
        &scripts,
        brushes,
        descriptors,
        structs,
        catalog,
        geometry.smodel_count,
    )
}
pub fn decode_reflection_probes(
    draw: &asset_world::WorldDraw,
    materials: &MaterialCatalog,
) -> Vec<Option<asset_material::TextureData>> {
    draw.reflection_probes
        .iter()
        .map(|probe| {
            let source = materials.images.get(probe.image?)?;
            if let Some(decoded) = &source.decoded {
                return Some(decoded.as_ref().clone());
            }
            asset_material::decode_reflection_probe_cubemap(source).ok()
        })
        .collect()
}

pub fn smodel_lighting_samples(
    grid: &asset_model::OwnedLightGrid,
    origins: Vec<(usize, [f32; 3])>,
    placements: &[Option<StaticModelPlacement>],
    clip: Option<&asset_world::ClipCollision>,
) -> Vec<asset_model::SmodelLightingSample> {
    use asset_model::model_lighting::build_smodel_lighting_samples_with_sight;
    use lighting_iw4::LIGHT_GRID_SIGHT_CONTENT_MASK as MASK;
    let origins: Vec<_> = origins
        .into_iter()
        .filter(|(slot, _)| placements.get(*slot).is_some_and(Option::is_some))
        .collect();
    match clip {
        Some(clip_map) => {
            let clear = |start, end| clip_map.box_sight_clear(start, end, MASK);
            build_smodel_lighting_samples_with_sight(&grid.view(), &origins, Some(&clear))
        }
        None => build_smodel_lighting_samples_with_sight(&grid.view(), &origins, None),
    }
}
