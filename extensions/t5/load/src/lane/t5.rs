use super::models::NativeMapXModelCatalog;
use super::sink::{CommonWalkSink, MaterialPopulationSink, ZoneWalkSink};
use crate::world::collision::build_t5_clip_collision;
use crate::world::entities::{dm_spawn_points_t5, intermission_view_t5, minimap_corners_t5};
use crate::zone::decoder::T5ZoneImageExt;
use std::path::Path;

use crate::world::world_t5::build_t5_world_draw;
use crate::zone::decoder::T5ZoneMemory;
use asset_core::FamilyId;
use asset_material::decode_material_color_maps;
use asset_transport::ZoneImage;
use asset_transport::progress::{LoadProgress, StageId};
use assets::PreparedWorld;
use assets::{CommonCensus, LoadedWorld, ZoneLane};
use assets::{LaneStatus, PreparedCapability};
use assets::{
    decode_reflection_probes,
    smodel_lighting_samples,
};

fn load_characters(
    path: &Path,
    image: &ZoneImage,
    names: &std::collections::BTreeSet<String>,
    material_seed: asset_material::MaterialCatalog,
) -> Result<
    (
        asset_model::BodyMeshBuild,
        asset_material::MaterialCatalog,
        asset_anim::XAnimBuild,
    ),
    String,
> {
    // Localized archives also own real character materials referenced by
    // the map archive. Resolve those definitions before capturing meshes.
    let mut material_seed = material_seed;
    if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        && let Some(localized) = crate::zone::localized::find_t5_localized_zone(path, None, stem)?
    {
        let localized_image =
            asset_transport::open_zone(&localized.path).map_err(|error| error.to_string())?;
        let header = localized_image
            .t5_header()
            .map_err(|error| error.to_string())?;
        let mut memory = T5ZoneMemory::for_header(&header);
        let mut stream = memory
            .stream(&localized_image.bytes)
            .map_err(|error| error.to_string())?;
        let mut sink = CommonWalkSink::default();
        sink.character_models = Some(Default::default());
        sink.seed_materials(material_seed);
        sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path(&localized.path));
        sink.set_capture_ns(crate::ID);
        ext_t5_fastfile::load_zone(&mut stream, &mut sink).map_err(|error| error.to_string())?;
        material_seed = sink.materials;
    }
    let header = image.t5_header().map_err(|e| e.to_string())?;
    let mut memory = T5ZoneMemory::for_header(&header);
    let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
    let mut sink = CommonWalkSink::default();
    sink.character_models = Some(names.clone());
    sink.seed_materials(material_seed);
    sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path(path));
    sink.set_capture_ns(crate::ID);
    ext_t5_fastfile::load_zone(&mut stream, &mut sink).map_err(|e| e.to_string())?;
    Ok((sink.character_bodies, sink.materials, sink.xanims))
}

pub struct T5Lane;

impl T5Lane {
    pub const GAME: FamilyId = crate::ID;
    pub const CAPABILITIES: &'static [(PreparedCapability, LaneStatus)] = &[
        (PreparedCapability::Envelope, LaneStatus::SupportedPopulated),
        (
            PreparedCapability::PreparedWorld,
            LaneStatus::SupportedPopulated,
        ),
        (
            PreparedCapability::CollisionSpawns,
            LaneStatus::SupportedPopulated,
        ),
        (
            PreparedCapability::WeaponCatalog,
            LaneStatus::MissingEvidence,
        ),
        (
            PreparedCapability::BodySkeleton,
            LaneStatus::MissingEvidence,
        ),
        (
            PreparedCapability::PlayableFfa,
            LaneStatus::UnsupportedByRuntimeProfile,
        ),
    ];
}

impl ZoneLane for T5Lane {
    fn game(&self) -> FamilyId {
        Self::GAME
    }

    fn capabilities(&self) -> &'static [(PreparedCapability, LaneStatus)] {
        Self::CAPABILITIES
    }

    fn character_loader(&self) -> Option<assets::CharacterLoader> {
        Some(load_characters)
    }

    fn load_world(
        &self,
        path: &Path,
        image: &ZoneImage,
        progress: &LoadProgress,
        _shared_surfaces: asset_model::SharedXModelSurfaces,
        material_seed: asset_material::MaterialCatalog,
        common_film_visions: &assets::FilmVisionCatalog,
    ) -> LoadedWorld {
        let stage = progress.begin_scoped(StageId::MapAssets, "header", None);
        let header = match image.t5_header() {
            Ok(h) => {
                stage.done();
                h
            }
            Err(e) => {
                stage.fail();
                return LoadedWorld::with_gap(
                    crate::world::policy::POLICY.draw,
                    PreparedCapability::PreparedWorld,
                    format!("T5 zone header: {e}"),
                    Some("assets::lane::t5::load_world/zone_header"),
                );
            }
        };

        let stage = progress.begin_scoped(StageId::MapAssets, "memory", None);
        let mut memory = T5ZoneMemory::for_header(&header);
        let mut stream = match memory.stream(&image.bytes) {
            Ok(s) => {
                stage.done();
                s
            }
            Err(e) => {
                stage.fail();
                return LoadedWorld::with_gap(
                    crate::world::policy::POLICY.draw,
                    PreparedCapability::PreparedWorld,
                    format!("T5 zone arenas: {e}"),
                    Some("assets::lane::t5::load_world/zone_arenas"),
                );
            }
        };

        let stage = progress.begin_scoped(StageId::MapAssets, "walk", None);
        let mut sink = ZoneWalkSink::default();
        let seeded_techsets = material_seed.technique_set_facts().to_vec();
        // Localized archives own actual model definitions referenced by comma
        // placeholders in the map. Keep their named meshes, never their arena
        // pointer identities, when starting the main archive.
        let mut material_seed = material_seed;
        if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
            match crate::zone::localized::find_t5_localized_zone(path, None, stem) {
                Ok(Some(localized)) => {
                    let population = (|| -> Result<ZoneWalkSink, String> {
                        let image = asset_transport::open_zone(&localized.path)
                            .map_err(|e| e.to_string())?;
                        let header = image.t5_header().map_err(|e| e.to_string())?;
                        let mut memory = T5ZoneMemory::for_header(&header);
                        let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
                        let mut donor = ZoneWalkSink::default();
                        donor.seed_materials(material_seed.clone());
                        donor.set_capture_zone(asset_core::ZoneOwner::from_zone_path(
                            &localized.path,
                        ));
                        donor.set_capture_ns(crate::ID);
                        ext_t5_fastfile::load_zone(&mut stream, &mut donor)
                            .map_err(|e| e.to_string())?;
                        Ok(donor)
                    })();
                    match population {
                        Ok(donor) => {
                            material_seed = donor.materials;
                            sink.map_xmodels = donor.map_xmodels;
                            sink.map_xmodels.begin_zone();
                        }
                        Err(_) => {}
                    }
                }
                Ok(None) => {}
                Err(_) => {},
            }
        }
        sink.seed_materials(material_seed);
        let (walked, mut map_sound) =
            assets::native_map_walk!(path, sink, stream, ext_t5_fastfile::load_zone, crate::ID);
        if let Some(Ok(catalog)) = map_sound.as_mut() {
            absorb_localized_map_sound(path, catalog);
        }
        stage.set_completed(sink.walked as u64);

        let clip = if let Some(geometry) = stream.clip_map() {
            match build_t5_clip_collision(&stream, geometry).and_then(|mut clip| {
                sink.map_xmodels
                    .attach_t5_clip_models(&stream, geometry, &mut clip)?;
                Ok(clip)
            }) {
                Ok(clip) => {
                    Some(clip)
                }
                Err(_) => None,
            }
        } else {
            None
        };

        let exp_fog = sink.exp_fog;
        let createart_name = sink.createart_name.clone();
        let t5_teamset = sink.t5_teamset.clone();
        let script_sound = std::mem::take(&mut sink.script_sound).finish();
        let mut scripts = std::mem::take(&mut sink.scripts);
        if let Some(entities) = crate::world::entities::map_ents_entity_string_t5(&stream) {
            scripts.set_entities_for_policy(entities.to_owned());
        }
        stage.finish_from(&walked);
        let stage = progress.begin_scoped(StageId::Images, "map", None);
        let compass = std::mem::take(&mut sink.compass).resolve(&sink.materials);
        let mut materials = std::mem::take(&mut sink.materials);
        materials.absorb_technique_set_tables(&seeded_techsets);
        materials.promote_fallback_tables();
        materials.absorb_feature_variant_donors();
        materials.reroute_stub_materials();
        let map_xmodels = std::mem::take(&mut sink.map_xmodels);
        let bodies = std::mem::take(&mut sink.bodies);
        let fpv_meshes = std::mem::take(&mut sink.fpv_meshes);
        let mut trees = asset_transport::NamespaceTrees::default();
        trees.adopt_zone(path);
        let _ = decode_material_color_maps(&trees, &mut materials, &stage, assets::session_load::load_pool());
        stage.done();
        let stage = progress.begin_scoped(StageId::MapAssets, "geometry", None);
        let Some(geometry) = stream.gfx_world() else {
            stage.fail();
            let dm_spawns = dm_spawn_points_t5(&stream);
            let mut loaded = LoadedWorld {
                weapon_assets: Default::default(),
                scripts,
                sound: map_sound,
                world: PreparedWorld {
                    policy: crate::world::policy::POLICY.draw,
                    exp_fog,
                    createart_name,
                    ..PreparedWorld::empty(crate::world::policy::POLICY.draw)
                },
                collision: clip,
                spawns: dm_spawns,
                bodies,
                fpv_meshes,
                facts: assets::MapFacts {
                    t5_teamset: t5_teamset.clone(),
                    script_sound: script_sound.clone(),
                    ..Default::default()
                },

                ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
            };
            loaded.push_gap(
                PreparedCapability::PreparedWorld,
                "no GfxWorld retained — nothing to draw",
                Some("assets::lane::t5::load_world/no_gfx_world"),
            );
            return loaded;
        };

        let world_draw = build_t5_world_draw(&stream, geometry, materials);
        stage.finish_from(&world_draw);
        match world_draw {
            Ok((mut draw, map_materials)) => {
                let mut map_xmodels = map_xmodels;
                if let Some(name) = geometry.sky_box_model.and_then(|p| stream.cstr(p).ok()) {
                    draw.sky_model = map_xmodels.take_named_mesh(name);
                }
                let map_models = super::build_t5_static_model_draw(&stream, geometry, map_xmodels);

                let asset_world::PreparedMapModels {
                    static_draw:
                        asset_world::StaticModelDraw {
                            meshes: static_model_meshes,
                            placements: static_model_instances,
                            ..
                        },
                    scene_assets: map_xmodel_scene_assets,
                    script_instances: script_model_instances,
                    script_brush_models,
                    flag_descriptors,
                    script_structs,
                    ..
                } = map_models;
                let intermission_view = intermission_view_t5(&stream);
                let minimap_corners = minimap_corners_t5(&stream);
                let north_yaw = crate::world::entities::worldspawn_north_yaw_t5(&stream);
                let dm_spawns = dm_spawn_points_t5(&stream);


                let reflection_probe_images =
                    decode_reflection_probes(&draw, &map_materials);

                let light_grid =
                    crate::model::lighting::capture_light_grid(&stream, geometry.light_grid);
                let smodel_lighting_samples = match &light_grid {
                    Some(grid) => {
                        smodel_lighting_samples(
                            grid,
                            crate::model::lighting::collect_t5_smodel_lighting_origins(
                                &stream, geometry,
                            ),
                            &static_model_instances,
                            clip.as_ref(),
                        )
                    }
                    None => {
                        Vec::new()
                    }
                };
                let min = draw.stats.min;
                let max = draw.stats.max;
                let world_bounds = draw.stats.bounds;
                LoadedWorld {
                    weapon_assets: Default::default(),
                    scripts,
                    sound: map_sound,
                    materials: map_materials,
                    world: PreparedWorld {
                        early_programs: None,
                        source_namespace: Some(crate::ID),
                        draw: Some(draw),
                        dynamic_light: None,
                        static_model_meshes,
                        static_model_instances,
                        map_xmodel_scene_assets,
                        script_model_instances,
                        script_brush_models,
                        flag_descriptors,
                        script_structs,
                        dyn_ents: asset_world::DynEntCatalog::default(),
                        smodel_lighting_samples,
                        light_grid,
                        fx: sink.fx,
                        fx_models: Default::default(),

                        fx_glass: None,
                        map_content: Default::default(),
                        impact_fx: sink.impact_fx.take_table(),
                        family_impact_fx: Default::default(),
                        reflection_probe_images,
                        intermission_view,
                        exp_fog,
                        native_vision: None,
                        native_visions: Default::default(),
                        film_vision: None,
                        film_visions: common_film_visions.clone(),
                        createart_name,
                        min,
                        max,
                        world_bounds,
                        policy: crate::world::policy::POLICY.draw,
                    },
                    collision: clip,
                    spawns: dm_spawns,
                    bodies,
                    fpv_meshes,
                    facts: assets::MapFacts {
                        minimap_corners,
                        north_yaw,
                        compass,
                        t5_teamset: t5_teamset.clone(),
                        script_sound: script_sound.clone(),
                        ..Default::default()
                    },

                    ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
                }
            }
            Err(e) => {
                let dm_spawns = dm_spawn_points_t5(&stream);
                let mut loaded = LoadedWorld {
                    weapon_assets: Default::default(),
                    scripts,
                    sound: map_sound,
                    world: PreparedWorld {
                        policy: crate::world::policy::POLICY.draw,
                        exp_fog,
                        createart_name,
                        ..PreparedWorld::empty(crate::world::policy::POLICY.draw)
                    },
                    collision: clip,
                    spawns: dm_spawns,
                    bodies,
                    fpv_meshes,
                    facts: assets::MapFacts {
                        t5_teamset: t5_teamset.clone(),
                        script_sound: script_sound.clone(),
                        ..Default::default()
                    },

                    ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
                };
                loaded.push_gap(
                    PreparedCapability::PreparedWorld,
                    format!("T5 world mesh: {e}"),
                    Some("assets::lane::t5::load_world/world_mesh"),
                );
                loaded
            }
        }
    }

    assets::native_lane_loaders!(
        t5_header,
        T5ZoneMemory,
        CommonWalkSink,
        MaterialPopulationSink,
        ext_t5_fastfile::load_zone,
        crate::ID,
        "T5",
        sink,
        weapons,
        {
            promote_weapon_models(
                &weapons,
                &sink.projectile_meshes,
                &sink.materials,
                &mut sink.fpv_meshes,
                &mut sink.world_weapons,
            );
        },
        scripts
    );

    fn load_common(
        &self,
        path: &Path,
        image: &ZoneImage,
        _profile: asset_core::RuntimeProfile,
        progress: &LoadProgress,
        decode_color_maps: bool,
        material_seed: asset_material::MaterialCatalog,
    ) -> CommonCensus {
        assets::native_common_walk!(
            path,
            image,
            material_seed,
            t5_header,
            T5ZoneMemory,
            CommonWalkSink,
            ext_t5_fastfile::load_zone,
            crate::ID,
            "T5",
            memory,
            stream,
            sink,
            report
        );
        report.push(format!(
            "s2 t5 walk: reuse_mat={} reuse_img={} pool_mat={} pool_img={}",
            sink.materials.link_reused_materials,
            sink.materials.link_reused_images,
            sink.materials.materials.len(),
            sink.materials.images.len(),
        ));
        let captured = sink.weapons.len();

        sink.weapons.resolve_reticles(&sink.materials);
        sink.weapons.resolve_projectile_fx_edges(&sink.fx);
        if let Some(table) = sink.impact_fx.table.as_ref() {
            sink.weapons.resolve_projectile_impact_fx(table);
        }
        sink.weapons
            .resolve_combat_fx(&sink.fx, &asset_game::TracerCatalog::default());
        let leftover_fx = sink.fx.len();
        let leftover_fx_gaps = sink.fx.capture_gaps;
        let projectile_keys = sink.weapons.projectile_model_hints();
        let mut weapons = sink.weapons.into_build();
        promote_weapon_models(
            &weapons,
            &sink.projectile_meshes,
            &sink.materials,
            &mut sink.fpv_meshes,
            &mut sink.world_weapons,
        );
        sink.projectile_meshes.keep_referenced(&projectile_keys);
        weapons.apply_stats_tables(sink.stats_tables.values());
        weapons.resolve_sz_xanim_edges(&sink.xanims);
        weapons.resolve_fpv_mesh_edges(&sink.fpv_meshes);
        weapons.resolve_world_model_edges(&sink.world_weapons);
        report.push(format!(
            "common_mp statsTable: tables={} item_groups={}",
            sink.stats_tables.len(),
            weapons.item_group_count(),
        ));
        let gun_named = weapons.gun_xmodel_count();
        report.push(format!(
        "common_mp weapons: {captured} captures → {} unique catalog ids (sorted); {gun_named} with gunXModel[0]",
        weapons.len()
    ));
        report.push(format!(
            "common_mp leftover t5 fx: {leftover_fx} captured ({leftover_fx_gaps} gaps)"
        ));
        report.push(format!(
        "common_mp FPV mesh catalog: {} bind-pose viewmodel_* meshes retained ({} with tag_view)",
        sink.fpv_meshes.len(),
        sink.fpv_meshes.tag_view_count()
    ));
        report.push(format!(
            "common_mp T5 xanims: {} captured ({} gaps)",
            sink.xanims.len(),
            sink.xanims.capture_gaps
        ));

        let mut materials = sink.materials;

        let pending_images = assets::shared_lane::plan_common_images(
            path,
            progress,
            &mut materials,
            &mut report,
            "T5",
            decode_color_maps,
        );
        report.push(format!(
            "common_mp T5 teamset scripts: {} (_teamset_*.gsc icons)",
            sink.teamsets.len()
        ));
        CommonCensus {
            pending_images,
            weapons,
            cac_tables: sink.stats_tables.into_values().collect(),
            material_population: materials,
            fpv: sink.fpv_meshes,
            projectile_meshes: sink.projectile_meshes,
            world_weapons: sink.world_weapons,
            xanims: sink.xanims,
            player_anim_sources: sink.player_anim_sources,
            fx: sink.fx,
            impact_fx: sink.impact_fx.take_table(),
            fx_models: sink.fx_models,
            report,
            teamsets: sink.teamsets,
            scene_models: sink.scene_models,
            film_visions: std::collections::BTreeMap::new(),
            ..Default::default()
        }
    }
}

fn promote_weapon_models(
    weapons: &asset_game::WeaponBuild,
    projectile_meshes: &asset_model::ProjectileMeshBuild,
    materials: &asset_material::MaterialCatalog,
    fpv_meshes: &mut asset_model::FpvMeshBuild,
    world_weapons: &mut asset_model::WorldWeaponBuild,
) {
    let namespace = crate::ID;
    for id in 1..=weapons.len() as u32 {
        for name in [
            weapons.gun_xmodel_of(id),
            weapons.hand_xmodel_of(id),
            weapons.rocket_model_of(id),
        ]
        .into_iter()
        .flatten()
        {
            if fpv_meshes.get(namespace, name).is_none()
                && let Some(entry) = projectile_meshes.get(namespace, name)
            {
                fpv_meshes.insert_in(namespace, entry.skel.clone(), Some(materials));
            }
        }
        if let Some(name) = weapons.world_model_of(id)
            && world_weapons.get(namespace, name).is_none()
            && let Some(entry) = projectile_meshes.get(namespace, name)
        {
            world_weapons.insert_in(namespace, entry.skel.clone(), Some(materials));
        }
    }
}

fn absorb_localized_map_sound(path: &Path, catalog: &mut asset_audio::SoundCatalog) -> String {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return "localized map sound gap: map zone has no name".into();
    };
    let found = match crate::zone::localized::find_t5_localized_zone(path, None, stem) {
        Ok(Some(found)) => found,
        Ok(None) => return format!("localized map sound: no language archive for {stem}"),
        Err(error) => return format!("localized map sound gap: {error}"),
    };
    let walk = || -> Result<(asset_audio::SoundCatalog, usize), String> {
        let image = asset_transport::open_zone(&found.path).map_err(|e| e.to_string())?;
        let header = image.t5_header().map_err(|e| e.to_string())?;
        let mut memory = T5ZoneMemory::for_header(&header);
        let mut stream = memory.stream(&image.bytes).map_err(|e| e.to_string())?;
        let mut sink = MaterialPopulationSink::default();
        sink.set_capture_zone(asset_core::ZoneOwner::from_zone_path(&found.path));
        sink.set_capture_ns(crate::ID);
        sink.sound = Some(asset_audio::ZoneSoundCapture::for_map(
            &found.path,
            crate::ID,
            "localized map",
        ));
        let walked = ext_t5_fastfile::load_zone(&mut stream, &mut sink).map(|_| ());
        let sound = sink.sound.take().ok_or("sound capture dropped")?;
        let part = sound.finish(walked.map_err(|e| e.to_string()))?;
        let aliases = part.sounds().len();
        Ok((part, aliases))
    };
    match walk() {
        Ok((part, aliases)) => {
            catalog.absorb(part);
            format!("localized map sound: {} {aliases} aliases", found.zone_name)
        }
        Err(error) => format!("localized map sound gap: {}: {error}", found.zone_name),
    }
}
