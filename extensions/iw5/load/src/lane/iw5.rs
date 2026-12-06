use super::sink::{CommonWalkSink, MaterialPopulationSink, ZoneWalkSink};
use crate::world::collision::{attach_iw5_static_models, build_iw5_clip_collision};
use crate::world::entities::{dm_spawn_points_iw5, intermission_view_iw5, minimap_corners_iw5};
use crate::zone::decoder::Iw5ZoneImageExt;
use std::path::Path;

use crate::world::world_iw5::build_iw5_world_draw;
use crate::zone::decoder::Iw5ZoneMemory;
use asset_anim::XAnimBuild;
use asset_core::FamilyId;
use asset_model::BodyMeshBuild;
use asset_transport::ZoneImage;
use asset_transport::progress::{LoadProgress, StageId};
use assets::PreparedWorld;
use assets::{CommonCensus, LaneGap, LoadedWorld, ZoneLane};
use assets::{LaneStatus, PreparedCapability};
use assets::{
    decode_reflection_probes,
    smodel_lighting_samples,
};

pub struct Iw5Lane;

impl Iw5Lane {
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
            LaneStatus::SupportedPopulated,
        ),
        (
            PreparedCapability::PlayableFfa,
            LaneStatus::UnsupportedByRuntimeProfile,
        ),
    ];

    fn stamp_map_tree_team_settings(path: &Path, loaded: &mut LoadedWorld) {
        if loaded.facts.team_settings.allies.is_some() || loaded.facts.team_settings.axis.is_some()
        {
            return;
        }
        match asset_transport::find_zone_for_tree(path, "code_post_gfx_mp") {
            Ok(found) => {
                let (arena, table) = crate::presentation::teams::load_iw5_team_sources(&found.path);
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if let Some(table) = table.as_ref() {
                    loaded.facts.team_settings = asset_game::team_settings_for_zone(
                        table,
                        crate::ID,
                        arena.as_deref(),
                        stem,
                    );
                    let settings = &loaded.facts.team_settings;
                    loaded.facts.objective_visuals =
                        asset_game::ObjectiveVisuals::from_faction_table(
                            table,
                            Some(
                                settings
                                    .allies_charset
                                    .as_deref()
                                    .unwrap_or(IW5_DEFAULT_ALLIES),
                            ),
                            Some(settings.axis_charset.as_deref().unwrap_or(IW5_DEFAULT_AXIS)),
                        );
                }
            }
            Err(_) => {}
        }
    }

    fn finish_loaded(
        scripts: Option<&(String, Option<String>)>,
        path: &Path,
        mut loaded: LoadedWorld,
    ) -> LoadedWorld {
        Self::stamp_map_tree_team_settings(path, &mut loaded);
        if let Some((entities, stand_in)) = scripts {
            loaded.scripts.set_entities(entities.clone());
            let map = path
                .file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase());
            if let (Some(stand_in), Some(map)) = (stand_in, map) {
                loaded
                    .scripts
                    .insert_source(&format!("maps/mp/{map}"), stand_in.clone());
            }
        }
        loaded
    }
}

impl ZoneLane for Iw5Lane {
    fn game(&self) -> FamilyId {
        Self::GAME
    }

    fn capabilities(&self) -> &'static [(PreparedCapability, LaneStatus)] {
        Self::CAPABILITIES
    }

    fn load_world(
        &self,
        path: &Path,
        image: &ZoneImage,
        progress: &LoadProgress,
        shared_surfaces: asset_model::SharedXModelSurfaces,
        material_seed: asset_material::MaterialCatalog,
        common_film_visions: &assets::FilmVisionCatalog,
    ) -> LoadedWorld {
        let stage = progress.begin_scoped(StageId::MapAssets, "header", None);
        let header = match image.iw5_header() {
            Ok(h) => {
                stage.done();
                h
            }
            Err(e) => {
                stage.fail();
                return Self::finish_loaded(
                    None,
                    path,
                    LoadedWorld::with_gap(
                        crate::world::policy::POLICY.draw,
                        PreparedCapability::PreparedWorld,
                        format!("IW5 zone header: {e}"),
                        Some("assets::lane::iw5::load_world/zone_header"),
                    ),
                );
            }
        };

        let stage = progress.begin_scoped(StageId::MapAssets, "memory", None);
        let mut memory = Iw5ZoneMemory::for_header(&header);
        let mut stream = match memory.stream(&image.bytes) {
            Ok(s) => {
                stage.done();
                s
            }
            Err(e) => {
                stage.fail();
                return Self::finish_loaded(
                    None,
                    path,
                    LoadedWorld::with_gap(
                        crate::world::policy::POLICY.draw,
                        PreparedCapability::PreparedWorld,
                        format!("IW5 zone arenas: {e}"),
                        Some("assets::lane::iw5::load_world/zone_arenas"),
                    ),
                );
            }
        };

        let stage = progress.begin_scoped(StageId::MapAssets, "walk", None);
        let mut sink = ZoneWalkSink::default();
        let seeded_techsets = material_seed.technique_set_facts().to_vec();
        sink.seed_materials(material_seed);
        sink.map_xmodels.shared_surfaces = shared_surfaces;
        let (walked, map_sound) =
            assets::native_map_walk!(path, sink, stream, ext_iw5_fastfile::load_zone, crate::ID);
        stage.set_completed(sink.walked as u64);
        let mut film_visions = common_film_visions.clone();
        film_visions.extend(std::mem::take(&mut sink.film_visions));
        let vision_name = path
            .file_stem()
            .and_then(|name| name.to_str())
            .map(|name| format!("vision/{}.vision", name.to_ascii_lowercase()));
        let film_vision = vision_name.as_ref().and_then(|name| film_visions.get(name)).and_then(|vision| vision.as_ref().ok()).copied();
        let exp_fog = sink.exp_fog.take();
        let script_sound = std::mem::take(&mut sink.script_sound).finish();
        let createart_name = sink.createart_name.take();
        let scripts = crate::world::entities::map_ents_entity_string_iw5(&stream)
            .map(crate::world::policy::POLICY.normalize_entities)
            .map(|entities| {
                let stand_in =
                    (!sink.iw5_map.is_empty()).then(|| sink.iw5_map.map_script(&entities));
                (entities, stand_in)
            });
        let compass = std::mem::take(&mut sink.compass).resolve(&sink.materials);
        let mut materials = sink.materials;
        materials.absorb_technique_set_tables(&seeded_techsets);
        materials.promote_fallback_tables();
        materials.reroute_stub_materials();
        stage.finish_from(&walked);
        let clip_stage = progress.begin_scoped(StageId::MapAssets, "collision", None);
        let map_xmodels = std::mem::take(&mut sink.map_xmodels);
        let bodies = std::mem::take(&mut sink.bodies);
        let fpv_meshes = std::mem::take(&mut sink.fpv_meshes);
        let map_xanims = std::mem::take(&mut sink.xanims);
        let mut map_fx = std::mem::take(&mut sink.fx);

        let clip = if let Some(geometry) = stream.clip_map() {
            match build_iw5_clip_collision(&stream, geometry) {
                Ok(mut clip) => {
                    attach_iw5_static_models(&stream, geometry, &sink.xmodel_coll, &mut clip);
                    clip.trigger_models = crate::world::entities::trigger_models_iw5(&stream);
                    Some(clip)
                }
                Err(_) => None,
            }
        } else {
            None
        };

        clip_stage.done();
        let stage = progress.begin_scoped(StageId::MapAssets, "geometry", None);
        let Some(geometry) = stream.gfx_world() else {
            stage.fail();
            let dm_spawns = dm_spawn_points_iw5(&stream);
            return Self::finish_loaded(
                scripts.as_ref(),
                path,
                LoadedWorld {
                    weapon_assets: Default::default(),
                    sound: map_sound,
                    world: PreparedWorld {
                        exp_fog,
                        createart_name,
                        policy: crate::world::policy::POLICY.draw,
                        ..PreparedWorld::empty(crate::world::policy::POLICY.draw)
                    },
                    collision: clip,
                    spawns: dm_spawns,
                    bodies: BodyMeshBuild::default(),
                    fpv_meshes,
                    xanims: XAnimBuild::default(),

                    gaps: vec![LaneGap {
                        capability: PreparedCapability::PreparedWorld,
                        reason: "no GfxWorld retained — nothing to draw".into(),
                        addr: Some("assets::lane::iw5::load_world/no_gfx_world"),
                    }],
                    ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
                },
            );
        };

        let world_draw = build_iw5_world_draw(&stream, geometry, materials);
        stage.finish_from(&world_draw);
        match world_draw {
            Ok((draw, map_materials)) => {
                let map_models = super::build_iw5_static_model_draw(&stream, geometry, map_xmodels);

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
                let intermission_view = intermission_view_iw5(&stream);
                let minimap_corners = minimap_corners_iw5(&stream);
                let north_yaw = crate::world::entities::worldspawn_north_yaw_iw5(&stream);
                let airstrike_height = crate::world::entities::airstrike_height_iw5(&stream);
                let dm_spawns = dm_spawn_points_iw5(&stream);

                let reflection_probe_images =
                    decode_reflection_probes(&draw, &map_materials);
                let light_grid =
                    crate::model::lighting::capture_light_grid(&stream, geometry.light_grid);
                let smodel_lighting_samples = match &light_grid {
                    Some(grid) => smodel_lighting_samples(
                        grid,
                        crate::model::lighting::collect_iw5_smodel_lighting_origins(
                            &stream, geometry,
                        ),
                        &static_model_instances,
                        clip.as_ref(),
                    ),
                    None => {
                        Vec::new()
                    }
                };
                Self::finish_loaded(
                    scripts.as_ref(),
                    path,
                    LoadedWorld {
                        weapon_assets: Default::default(),
                        sound: map_sound,
                        materials: map_materials,
                        world: PreparedWorld {
                            fx: std::mem::take(&mut map_fx),
                            film_vision,
                            film_visions,
                            min: draw.stats.min,
                            max: draw.stats.max,
                            world_bounds: draw.stats.bounds,
                            draw: Some(draw),
                            static_model_meshes,
                            static_model_instances,
                            map_xmodel_scene_assets,
                            script_model_instances,
                            script_brush_models,
                            flag_descriptors,
                            script_structs,
                            intermission_view,
                            light_grid,
                            reflection_probe_images,
                            exp_fog,
                            createart_name,
                            policy: crate::world::policy::POLICY.draw,
                            smodel_lighting_samples,
                            ..PreparedWorld::empty(crate::world::policy::POLICY.draw)
                        },
                        collision: clip,
                        spawns: dm_spawns,
                        bodies,
                        fpv_meshes,
                        xanims: map_xanims,
                        facts: assets::MapFacts {
                            script_sound: script_sound.clone(),
                            minimap_corners,
                            north_yaw,
                            airstrike_height,
                            compass,
                            ..Default::default()
                        },

                        ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
                    },
                )
            }
            Err(e) => {
                let dm_spawns = dm_spawn_points_iw5(&stream);
                Self::finish_loaded(
                    scripts.as_ref(),
                    path,
                    LoadedWorld {
                        weapon_assets: Default::default(),
                        sound: map_sound,
                        world: PreparedWorld {
                            fx: std::mem::take(&mut map_fx),
                            film_vision,
                            film_visions,
                            exp_fog,
                            createart_name,
                            policy: crate::world::policy::POLICY.draw,
                            ..PreparedWorld::empty(crate::world::policy::POLICY.draw)
                        },
                        collision: clip,
                        spawns: dm_spawns,
                        bodies,
                        fpv_meshes,
                        xanims: map_xanims,

                        gaps: vec![LaneGap {
                            capability: PreparedCapability::PreparedWorld,
                            reason: format!("world draw: {e}"),
                            addr: Some("assets::lane::iw5::load_world/world_mesh"),
                        }],
                        ..LoadedWorld::empty(crate::world::policy::POLICY.draw)
                    },
                )
            }
        }
    }

    assets::native_lane_loaders!(
        iw5_header,
        Iw5ZoneMemory,
        CommonWalkSink,
        MaterialPopulationSink,
        ext_iw5_fastfile::load_zone,
        crate::ID,
        "IW5",
        sink,
        weapons,
        {}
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
            iw5_header,
            Iw5ZoneMemory,
            CommonWalkSink,
            ext_iw5_fastfile::load_zone,
            crate::ID,
            "IW5",
            memory,
            stream,
            sink,
            report
        );
        sink.weapons.resolve_reticles(&sink.materials);
        let captured = sink.weapons.len();
        let mut weapons = sink.weapons.into_build();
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
        "common_mp weapons: {captured} captures -> {} unique catalog ids (sorted); {gun_named} with gunXModel[0]; {} with szXAnims[IDLE]; {} with any szXAnims slot",
        weapons.len(),
        weapons.idle_anim_count(),
        weapons.sz_xanims_count()
    ));
        report.push(format!(
        "common_mp FPV mesh catalog: {} bind-pose viewmodel_* meshes retained ({} with tag_view)",
        sink.fpv_meshes.len(),
        sink.fpv_meshes.tag_view_count()
    ));

        report.push(format!(
            "common_mp XAnimParts: {} captured ({} gaps)",
            sink.xanims.len(),
            sink.xanims.capture_gaps
        ));
        report.push(format!(
            "common_mp IW5 materials: {} authored ({} techsets, {} images, {} capture gaps)",
            sink.materials.materials.len(),
            sink.materials.technique_set_facts().len(),
            sink.materials.images.len(),
            sink.materials.capture_gaps
        ));
        let light_defs = crate::world::world_iw5::capture_iw5_light_defs(&stream, &sink.materials);
        report.push(format!(
            "GfxLightDef common_mp: table={} bodies={} recorded={}",
            sink.light_def_table,
            sink.light_def_bodies,
            light_defs.len()
        ));
        let mut materials = sink.materials;

        let pending_images = assets::shared_lane::plan_common_images(
            path,
            progress,
            &mut materials,
            &mut report,
            "IW5",
            decode_color_maps,
        );
        CommonCensus {
            pending_images,
            weapons,
            film_visions: sink.film_visions,
            cac_tables: sink.stats_tables.into_values().collect(),
            material_population: materials,
            fpv: sink.fpv_meshes,
            world_weapons: sink.world_weapons,
            xanims: sink.xanims,
            player_anim_sources: sink.player_anim_sources,
            light_defs,
            fx: sink.fx,
            scene_models: sink.scene_models,
            shared_surfaces: sink.shared_surfaces,
            report,
            ..Default::default()
        }
    }
}

const IW5_DEFAULT_ALLIES: &str = "sas_urban";
const IW5_DEFAULT_AXIS: &str = "opforce_henchmen";
