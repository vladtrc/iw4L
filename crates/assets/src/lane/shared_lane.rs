#[macro_export]
macro_rules! native_lane_loaders {
    ($header:ident, $memory:ty, $common:ty, $population:ty, $walk:path, $family:expr, $label:literal, $sink:ident, $weapons:ident, $promote:block $(, $scripts:ident)?) => {
        fn load_shell_zone(
            &self,
            path: &std::path::Path,
            image: &asset_transport::ZoneImage,
            progress: &asset_transport::progress::LoadProgress,
            startup: bool,
            mut material_seed: asset_material::MaterialCatalog,
        ) -> $crate::ShellZoneCapture {
            let mut capture = || {
                let header = image.$header().map_err(|e| e.to_string())?;
                let mut memory = <$memory>::for_header(&header);
                let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
                let mut $sink = <$common>::default();
                $sink.stage = Some(progress.begin_scoped(asset_transport::progress::StageId::CommonAssets, "shell CAC", None));
                material_seed.set_shell_metadata();
                $sink.seed_materials(std::mem::take(&mut material_seed));
                $sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path(path));
                $sink.set_capture_ns($family);
                $sink.shell_only = true;
                $sink.shell_startup = startup;
                let walk = $walk(&mut stream, &mut $sink);
                if let Some(stage) = $sink.stage.take() {
                    stage.finish_from(&walk);
                }
                let mut report = vec![format!(
                    "shell CAC: {} walked {} assets",
                    path.display(),
                    $sink.walked
                )];
                if let Err(error) = walk {
                    report.push(format!("shell CAC: walk stopped: {error}"));
                }
                $sink.weapons.resolve_reticles(&$sink.materials);
                let mut $weapons = $sink.weapons.into_build();

                $promote
                $weapons.apply_stats_tables($sink.stats_tables.values());
                $sink.shell_anims
                    .resolve(&mut $weapons, $sink.materials.capture_zone());
                $weapons.resolve_fpv_mesh_edges(&$sink.fpv_meshes);
                $weapons.resolve_world_model_edges(&$sink.world_weapons);
                Ok::<_, String>($crate::ShellZoneCapture {
                    weapons: $weapons,
                    material_population: $sink.materials,
                    cac_tables: $sink.stats_tables.into_values().collect(),
                    fpv: $sink.fpv_meshes,
                    world_weapons: $sink.world_weapons,

                    $($scripts: $sink.$scripts,)?
                    report,
                    ..Default::default()
                })
            };
            capture().unwrap_or_else(|error| $crate::ShellZoneCapture {
                material_population: material_seed,
                report: vec![format!("shell CAC: {}: {error}", path.display())],
                ..Default::default()
            })
        }

        fn load_material_population(
            &self,
            path: &std::path::Path,
            image: &asset_transport::ZoneImage,
            _progress: &asset_transport::progress::LoadProgress,
            material_seed: asset_material::MaterialCatalog,
        ) -> $crate::MaterialPopulation {
            let family = $label;
            let zone_name = path.file_stem().map_or_else(
                || "startup".to_owned(),
                |stem| stem.to_string_lossy().into_owned(),
            );
            let header = match image.$header() {
                Ok(header) => header,
                Err(error) => {
                    return $crate::MaterialPopulation {
                        materials: material_seed,
                        report: vec![format!("startup materials: {family} zone header: {error}")],
                        ..Default::default()
                    };
                }
            };
            let mut memory = <$memory>::for_header(&header);
            let mut stream = match memory.stream(&image.bytes) {
                Ok(stream) => stream,
                Err(error) => {
                    return $crate::MaterialPopulation {
                        materials: material_seed,
                        report: vec![format!("startup materials: {family} zone arenas: {error}")],
                        ..Default::default()
                    };
                }
            };
            let mut sink = <$population>::default();
            sink.seed_materials(material_seed);
            sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path(path));
            sink.set_capture_ns($family);
            sink.sound =
                asset_audio::ZoneSoundCapture::claim_common(path, $family, "material population");
            let walk = $walk(&mut stream, &mut sink);
            if let Some(sound) = sink.sound.take() {
                sound.deposit(walk.as_ref().map(|_| ()).map_err(|e| e.to_string()));
            }
            let mut report = Vec::new();
            if let Err(error) = walk {
                report.push(format!(
                    "startup materials: {family} walk stopped after {} assets — {error}",
                    sink.walked
                ));
            }
            let memory = sink.materials.image_memory();
            report.push(format!(
                "startup material walk: zone={zone_name} assets={} materials={} images={} decoded={} fpv=0 weapons=0 (materials-only sink; not load_common)",
                sink.walked,
                sink.materials.materials.len(),
                memory.images,
                memory.decoded_images,
            ));
            $crate::MaterialPopulation {
                xanims: Default::default(),
                walked: sink.walked,
                light_defs: Vec::new(),
                materials: sink.materials,
                report,
                cac_tables: sink.stats_tables.into_values().collect(),
                scripts: sink.scripts,
            }
        }
    };
}

#[macro_export]
macro_rules! native_common_walk {
    ($path:ident, $image:ident, $material_seed:ident, $header:ident, $memory:ty, $common:ty, $walk:path, $family:expr, $label:literal, $arena:ident, $stream:ident, $sink:ident, $report:ident) => {
        let family = $label;
        let header = match $image.$header() {
            Ok(header) => header,
            Err(error) => {
                return $crate::CommonCensus {
                    report: vec![format!("common_mp models: {family} zone header: {error}")],
                    ..Default::default()
                };
            }
        };
        let mut $arena = <$memory>::for_header(&header);
        let mut $stream = match $arena.stream(&$image.bytes) {
            Ok($stream) => $stream,
            Err(error) => {
                return $crate::CommonCensus {
                    report: vec![format!("common_mp models: {family} zone arenas: {error}")],
                    ..Default::default()
                };
            }
        };
        let mut $sink = <$common>::default();
        $sink.seed_materials($material_seed);
        $sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path($path));
        $sink.set_capture_ns($family);
        $sink.sound = asset_audio::ZoneSoundCapture::claim_common($path, $family, "common census");
        let walk = $walk(&mut $stream, &mut $sink);
        if let Some(sound) = $sink.sound.take() {
            sound.deposit(walk.as_ref().map(|_| ()).map_err(|e| e.to_string()));
        }
        let mut $report = vec![format!(
            "common_mp ({family}): walked {} assets",
            $sink.walked
        )];
        if let Err(error) = walk {
            $report.push(format!(
                "common_mp {family} walk: stopped after {} assets — {error}",
                $sink.walked
            ));
        }
        $report.push(format!(
            "common_mp {family} pointer drift: {} unsettled offsets",
            $stream.unsettled_offsets()
        ));
    };
}

pub fn plan_common_images(
    path: &std::path::Path,
    progress: &asset_transport::progress::LoadProgress,
    materials: &mut asset_material::MaterialCatalog,
    report: &mut Vec<String>,
    family: &str,
    decode_color_maps: bool,
) -> Option<asset_material::material_images::ImageDemandPlan> {
    if !decode_color_maps {
        return None;
    }
    let stage = progress.begin_scoped(
        asset_transport::progress::StageId::Images,
        "common_mp",
        None,
    );
    let (inline, plan) = asset_material::material_images::plan_material_color_maps(
        path,
        materials,
        &stage,
        crate::session_load::load_pool(),
    );
    report.push(format!(
        "common_mp {family} IWD color maps: {} claimed for the merged pool, {} in-zone bodies decoded here ({} missing, {} unsupported)",
        plan.len(), inline.decoded, inline.missing, inline.unsupported
    ));
    stage.done();
    Some(plan)
}

#[macro_export]
macro_rules! native_map_walk {
    ($path:ident, $sink:ident, $stream:ident, $walk:path, $family:expr) => {{
        $sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path($path));
        $sink.set_capture_ns($family);
        $sink.sound = Some(asset_audio::ZoneSoundCapture::for_map(
            $path, $family, "map",
        ));
        let walked = $walk(&mut $stream, &mut $sink);
        let sound = $sink
            .sound
            .take()
            .map(|sound| sound.finish(walked.as_ref().map(|_| ()).map_err(|e| e.to_string())));
        (walked, sound)
    }};
}

pub fn report_map_walk<T, E: std::fmt::Display>(
    report: &mut Vec<String>,
    stage: &asset_transport::progress::StageHandle,
    walked: usize,
    result: &Result<T, E>,
) {
    match result {
        Ok(_) => report.push(format!("zone walk: complete, {walked} assets")),
        Err(e) => report.push(format!("zone walk: stopped after {walked} assets — {e}")),
    }
    stage.set_completed(walked as u64);
}
