use asset_model::*;

asset_model::impl_native_model_catalog!(
    "t5", capture_t5, ext_t5_fastfile::ZoneStream<'_>, ext_t5_fastfile::ScriptStrings;
    BodyMeshBuildCapture for BodyMeshBuild => |stream, geometry, strings, materials| {
        super::capture::capture_body_skel_t5(stream, strings, geometry, Some(materials))
    }
);

asset_model::impl_native_model_catalog!(
    "t5", capture_t5, ext_t5_fastfile::ZoneStream<'_>, ext_t5_fastfile::ScriptStrings;
    FpvMeshBuildCapture for FpvMeshBuild => |stream, geometry, strings, materials| {
        let Some(name_ptr) = geometry.name else { return; };
        let Ok(name) = stream.cstr(name_ptr) else { return; };
        if super::policy::classify(name) != Some(ModelKind::Fpv) {
            return;
        }
        super::capture::capture_fpv_skel_t5(stream, strings, geometry, Some(materials))
    }
);

asset_model::impl_native_model_catalog!(
    "t5", capture_t5, ext_t5_fastfile::ZoneStream<'_>, ext_t5_fastfile::ScriptStrings;
    ProjectileMeshBuildCapture for ProjectileMeshBuild => |stream, geometry, strings, materials| {
        super::capture::capture_xmodel_skel_t5(stream, strings, geometry, materials)
    }
);

asset_model::impl_native_model_catalog!(
    "t5", capture_t5, ext_t5_fastfile::ZoneStream<'_>, ext_t5_fastfile::ScriptStrings;
    WorldWeaponBuildCapture for WorldWeaponBuild => |stream, geometry, strings, materials| {
        super::capture::capture_world_weapon_skel_t5(stream, strings, geometry, Some(materials))
    }
);
