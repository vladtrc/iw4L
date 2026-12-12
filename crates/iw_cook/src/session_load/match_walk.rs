use super::*;

static NEXT_PRODUCTS_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

enum OpenedMap {
    Native(PathBuf, Arc<asset_transport::ZoneImage>),
    Cooked(
        PathBuf,
        asset_core::FamilyId,
        asset_core::RuntimeProfile,
        Box<LoadedWorld>,
    ),
}

impl OpenedMap {
    fn path(&self) -> &Path {
        match self {
            Self::Native(path, _) | Self::Cooked(path, ..) => path,
        }
    }
    fn family(&self) -> asset_core::FamilyId {
        match self {
            Self::Native(_, image) => image.game,
            Self::Cooked(_, family, ..) => *family,
        }
    }
    fn profile(&self) -> Result<asset_core::RuntimeProfile, String> {
        match self {
            Self::Native(_, image) => image.runtime_profile(),
            Self::Cooked(_, _, profile, _) => Ok(*profile),
        }
    }
}

fn loaded_world_key(path: &Path, common: &Path, families: &frame::AssetFamilies) -> String {
    let revision = games_root().map_or(0, |root| asset_transport::installation_revision(&root.0));
    asset_transport::artifact_cache::cooked_key(
        "loaded_world_v3",
        &[
            path.to_string_lossy().as_bytes(),
            common.to_string_lossy().as_bytes(),
            &revision.to_le_bytes(),
            format!("{families:?}").as_bytes(),
        ],
    )
}

fn read_loaded_world(key: &str, path: &Path) -> Result<OpenedMap, String> {
    let mapped = asset_transport::iwpack::selected_product("loaded_world", key)
        .ok_or_else(|| format!("selected iwpack is missing loaded world {}", path.display()))?;
    let (profile, family, mut loaded) = bincode::deserialize::<(
        asset_core::RuntimeProfile,
        asset_core::FamilyId,
        LoadedWorld,
    )>(&mapped)
    .map_err(|error| format!("invalid cooked loaded world {}: {error}", path.display()))?;
    if loaded.world.policy.family != family {
        return Err(format!("cooked world family mismatch: {}", path.display()));
    }
    loaded.xanims.restore_cooked_decode_slots();
    Ok(OpenedMap::Cooked(
        path.to_owned(),
        family,
        profile,
        Box::new(loaded),
    ))
}

fn record_loaded_world(
    key: &str,
    profile: asset_core::RuntimeProfile,
    family: asset_core::FamilyId,
    loaded: &LoadedWorld,
) -> Result<(), String> {
    if !asset_transport::iwpack::recording() {
        return Ok(());
    }
    asset_transport::cache_put_with("loaded_world", key, |file| {
        use std::io::Write;
        let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);
        bincode::serialize_into(&mut writer, &(profile, family, loaded))
            .map_err(std::io::Error::other)?;
        writer.flush()
    })
    .map_err(|error| format!("cooked map products: {error}"))
}

/// The match load, with the other worlds of a merged map (`atlas_worlds`)
/// drawn alongside the match's, each at its slab.
pub async fn load_prepared_match_with_atlas(
    zone_ff: Result<PathBuf, String>,
    common_mp: Result<PathBuf, String>,
    progress: LoadProgress,
    families: frame::AssetFamilies,
    atlas: atlas_worlds::AtlasLoad,
    expected_profile: Option<asset_core::RuntimeProfile>,
    games: Option<asset_transport::GamesRoot>,
    requested_zone: &str,
) -> MatchLoadOutcome {
    let sound_path = zone_ff.clone();
    let expected_sound_profile = expected_profile.unwrap_or_else(|| {
        if requested_zone.starts_with("mp_") || requested_zone.contains(":mp_") {
            asset_core::RuntimeProfile::Multiplayer
        } else {
            asset_core::RuntimeProfile::Campaign
        }
    });
    let sound_task = match (&games, &sound_path) {
        (Some(games), Ok(path)) => {
            let (games, path, families) = (games.clone(), path.clone(), families.clone());
            Some(crate::spawn_load(async move {
                asset_audio::gather_sound_sources_for_profile(
                    &games,
                    &path,
                    expected_sound_profile,
                    |ns| families.enabled(ns.as_str()),
                )
            }))
        }
        _ => None,
    };
    let sound_iwd_task = match (&games, &sound_path) {
        (Some(games), Ok(path)) => {
            let (games, path, families) = (games.clone(), path.clone(), families.clone());
            Some(crate::spawn_load(async move {
                let mut trees = asset_transport::NamespaceTrees::discover(&games);
                trees.adopt_zone(&path);
                trees.retain(|ns| families.enabled(ns.as_str()));
                asset_transport::NamespaceSoundIwd::open_for_match(&trees)
            }))
        }
        _ => None,
    };
    let mut image_trees = games_root()
        .map(|root| asset_transport::NamespaceTrees::discover(&root))
        .unwrap_or_else(|_| asset_transport::NamespaceTrees::default());
    let atlas_worlds::AtlasLoad {
        multiplayer,
        space: atlas_space,
        characters,
        regions: atlas_regions,
        zones: atlas_zones,
        doors: atlas_doors,
        replacements: atlas_replacements,
        trims: atlas_trims,
        refusal: atlas_refusal,
    } = atlas;
    if let Some(error) = atlas_refusal {
        return MatchLoadOutcome::Refused(error);
    }
    let zone_name = zone_ff
        .as_ref()
        .ok()
        .and_then(|path| path.file_stem())
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or(String::new());

    let pack_key = if multiplayer.is_none()
        && atlas_zones.is_empty()
        && atlas_regions.is_empty()
        && characters.is_empty()
        && atlas_doors.is_empty()
        && atlas_trims.is_empty()
        && atlas_replacements.is_empty()
    {
        zone_ff
            .as_ref()
            .ok()
            .zip(common_mp.as_ref().ok())
            .map(|(map, common)| loaded_world_key(map, common, &families))
    } else {
        None
    };
    let map_open = {
        let zone_ff = zone_ff.clone();
        let progress = progress.clone();
        let pack_key = pack_key.clone();
        spawn_load(async move {
            let path = match zone_ff {
                Ok(path) => path,
                Err(error) => {
                    progress.record_skipped_scoped(StageId::MapAssets, "open");
                    return Err(format!("zone not found: {error}"));
                }
            };
            if asset_transport::iwpack::selected_pack_active() {
                progress.record_skipped_scoped(StageId::MapAssets, "open");
                let key = pack_key
                    .as_deref()
                    .ok_or_else(|| "selected iwpack does not admit this composed map".to_owned())?;
                return read_loaded_world(key, &path);
            }
            let stage = progress.begin_scoped(StageId::MapAssets, "open", None);
            progress.begin_zone_open();
            let opened = open_zone_shared(&path);
            finish_zone_open(stage, &opened);
            let image = opened.map_err(|error| format!("open zone: {error}"))?;
            progress.record_zone_image_bytes(image.bytes.len());
            Ok::<_, String>(OpenedMap::Native(path, image))
        })
    };

    let opened_map = map_open.await;
    if progress.is_canceled() {
        drop(opened_map);
        diag::info!(
            World,
            "match walk: canceled before the map walk — load retargeted"
        );
        return MatchLoadOutcome::Canceled;
    }
    let profile = match &opened_map {
        Ok(map) => match map.profile() {
            Ok(profile) => profile,
            Err(error) => return MatchLoadOutcome::Refused(error),
        },
        Err(error) => return MatchLoadOutcome::Refused(error.clone()),
    };
    if let Ok(map) = &opened_map
        && !families.enabled(map.family().as_str())
    {
        return MatchLoadOutcome::Refused(format!(
            "Map family is disabled or unavailable: {}",
            map.path().display()
        ));
    }
    if let Some(expected) = expected_profile
        && profile != expected
    {
        return MatchLoadOutcome::Refused(format!(
            "Requested {} level '{zone_name}', but its content is {}",
            expected.token(),
            profile.token()
        ));
    }
    let common_mp = if profile == asset_core::RuntimeProfile::Campaign {
        let path = opened_map.as_ref().unwrap().path();
        find_zone_for_tree(path, profile.common_zone()).map(|found| found.path)
    } else {
        common_mp
    };
    let runtime_common = match &common_mp {
        Ok(path) => path,
        Err(error) => return MatchLoadOutcome::Refused(error.clone()),
    };
    image_trees.adopt_zone(runtime_common);
    if let Ok(path) = &zone_ff {
        image_trees.adopt_zone(path);
    }
    for (_, _, path) in &atlas_zones {
        image_trees.adopt_zone(path);
    }
    if let Some(scene) = &multiplayer {
        image_trees.adopt_zone(&scene.path);
    }
    image_trees.retain(|ns| families.enabled(ns.as_str()));
    diag::info!(
        World,
        "runtime profile: {} common={}",
        profile.token(),
        runtime_common.display()
    );
    if profile == asset_core::RuntimeProfile::Campaign && !atlas_zones.is_empty() {
        return MatchLoadOutcome::Refused(
            "Campaign worlds cannot be composed as multiplayer atlas regions".into(),
        );
    }
    let mut donor_report = Vec::new();
    let key = CommonKey::for_match(
        zone_ff.as_ref().ok().map(PathBuf::as_path),
        common_mp.as_ref().ok().map(PathBuf::as_path),
        &mut donor_report,
        families.clone(),
        profile,
    );
    let waiting = progress.begin_scoped(StageId::CommonAssets, "shared common", None);
    let common = match ensure_common(key).await {
        Ok((common, _)) => {
            waiting.done();
            common
        }
        Err(error) => {
            waiting.fail();
            return MatchLoadOutcome::Refused(error);
        }
    };
    if progress.is_canceled() {
        diag::info!(
            World,
            "match walk: canceled while the common set was prepared — load retargeted"
        );
        return MatchLoadOutcome::Canceled;
    }

    let donor_images = common.start_donor_images(&progress);
    let common_images = hold_image_plan(
        "common_mp FPV",
        common.fpv_plan.clone(),
        load_jobs::open(JobKind::ImageDecode).namespace("iw4"),
    );
    let ui_images = common.ui_images.clone();
    let common_profile_id = common.id;
    let packed_plan_remap = common.packed_plan_remap.clone();

    common_cache::evict_common_after_handoff();
    let products = match Arc::try_unwrap(common) {
        Ok(owned) => owned.products,
        Err(shared) => shared.products.clone(),
    };
    let CommonProducts {
        mut campaign_hud,
        scripts: mut iw4_scripts,
        material_seed,
        mut map_payloads,
        scene_models: mut common_scene_models,
        light_defs: common_light_defs,
        pen_table: common_pen_table,
        pen_table_loaded: common_pen_loaded,
        lochit_table: common_lochit_table,
        tracers: mut common_tracers,
        teamsets,
        film_visions: common_film_visions,
        mut weapons,
        mut fpv_meshes,
        mut world_weapons,
        mut projectile_meshes,
        mut xanims,
        fx: common_fx,
        fx_models: common_fx_models,
        impact_fx: common_impact,
        seed_xanims,
        seed_fx,
        seed_impact_fx,
        material_donors,
        mut strings,
        ..
    } = products;

    let atlas_walks;
    let mut atlas_report = Vec::new();
    let (mut loaded, map_namespace) = match opened_map {
        Ok(OpenedMap::Cooked(_, game, _, mut loaded)) => {
            let Some(remap) = packed_plan_remap.as_ref() else {
                return MatchLoadOutcome::Refused(
                    "Cooked map requires its matching cooked common products".into(),
                );
            };
            atlas_walks = Vec::new();
            for image in &mut loaded.materials.images {
                image.pending_decode = image
                    .pending_decode
                    .and_then(|old| remap.get(&old).copied());
                if let Some(new) = image.decoded_by.and_then(|old| remap.get(&old).copied()) {
                    image.decoded_by = Some(new);
                }
            }
            (*loaded, Some(game))
        }
        Ok(OpenedMap::Native(path, image)) => {
            let game = image.game;
            let Some(selected) = lane(game) else {
                return MatchLoadOutcome::Refused(format!(
                    "zone lane not installed: {}",
                    game.as_str()
                ));
            };
            let shared_surfaces = map_payloads.take_surfaces(game);
            atlas_walks = match atlas_worlds::walk_atlas_worlds(
                atlas_zones,
                &atlas_regions,
                &material_seed,
                &common_film_visions,
                &progress,
            ) {
                Ok(walks) => walks,
                Err(_) if progress.is_canceled() => return MatchLoadOutcome::Canceled,
                Err(error) => return MatchLoadOutcome::Refused(error),
            };
            if progress.is_canceled() {
                return MatchLoadOutcome::Canceled;
            }
            let loaded = selected.load_world(
                &path,
                &image,
                &progress,
                shared_surfaces,
                material_seed,
                &common_film_visions,
            );
            if let Some(key) = pack_key.as_deref()
                && let Err(error) = record_loaded_world(key, profile, game, &loaded)
            {
                return MatchLoadOutcome::Refused(error);
            }
            (loaded, Some(game))
        }
        Err(gap) => {
            return MatchLoadOutcome::Refused(gap);
        }
    };

    if let Some(scene) = &multiplayer {
        if profile != asset_core::RuntimeProfile::Multiplayer {
            return MatchLoadOutcome::Refused(
                "scene multiplayer source is not a multiplayer map".into(),
            );
        }
        if let Err(error) = super::multiplayer::replace_world(
            &mut loaded,
            scene,
            &zone_name,
            &progress,
            &common_film_visions,
            atlas_regions.first().copied().flatten(),
        ) {
            return MatchLoadOutcome::Refused(error);
        }
    }

    let Some(map_family) = map_namespace else {
        return MatchLoadOutcome::Refused("map family missing".into());
    };
    let Some(map_script_policy) = crate::map_script_family(map_family) else {
        return MatchLoadOutcome::Refused(format!(
            "map script policy not installed: {}",
            map_family.as_str()
        ));
    };
    let LoadedWorld {
        weapon_assets,
        scripts: map_scripts,
        mut world,
        mut materials,
        collision: clip,
        spawns: dm_spawns,
        mut bodies,
        fpv_meshes: map_fpv,
        xanims: map_xanims,
        mut facts,
        arena_bytes: _,
        sound,
        gaps,
    } = loaded;
    let mut report = Vec::new();
    let character_performances = match super::characters::capture(
        &characters,
        &mut materials,
        &mut bodies,
        &progress,
        &mut report,
    ) {
        Ok(performances) => performances,
        Err(error) => return MatchLoadOutcome::Refused(error),
    };
    if multiplayer.is_none() {
        world.source_namespace = map_namespace;
    }
    let mut player_anim_sources = map_payloads.take_animations(map_family);
    player_anim_sources.compile();

    if facts.team_settings.allies.is_none()
        && facts.team_settings.axis.is_none()
        && let Some(name) = facts.t5_teamset.as_ref()
        && let Some(icons) = teamsets.get(name)
    {
        facts.team_settings = icons.clone();
    }
    if facts.t5_teamset.is_some() {
        facts.script_sound.attackers = facts
            .script_sound
            .attackers
            .or_else(|| facts.team_settings.attackers.clone());
        facts.script_sound.defenders = facts
            .script_sound
            .defenders
            .or_else(|| facts.team_settings.defenders.clone());
    }
    if let Some(make) = asset_game::team_family(map_family).and_then(|family| family.objectives) {
        facts.objective_visuals = make(&facts.team_settings);
    }
    if let Some(complete) =
        asset_world::world_family(map_family).and_then(|policy| policy.complete_objective_models)
    {
        let names: Vec<_> = facts.objective_visuals.model_names().collect();
        complete(&mut world.map_xmodel_scene_assets, &names, &world_weapons);
    }
    if map_script_policy.project_factions {
        foreign_faction_rows(&mut iw4_scripts, &facts.team_settings);
    }
    let map_scripts = if let Some(compile) = map_script_policy.compile {
        let scripts = compile(&map_scripts, &zone_name, &facts);
        scripts
    } else {
        map_scripts
    };
    let mut scripts = iw4_scripts;
    scripts.overlay(map_scripts);
    scripts.finish_entity_policy();
    scripts.insert_source("iw4l_maps/barrels", crate::map_scripts::BARRELS.to_owned());
    for (module, source) in crate::map_script_builtin_sources() {
        scripts.insert_source(module, source.to_owned());
    }

    if !weapon_assets.weapons.is_empty() || profile == asset_core::RuntimeProfile::Campaign {
        weapons.overlay_authored(weapon_assets.weapons);
        world_weapons.absorb(weapon_assets.world_models);
        projectile_meshes.absorb(weapon_assets.projectiles);
        common_tracers.absorb_definitions(weapon_assets.tracers);
    }
    xanims.absorb(seed_xanims);
    xanims.absorb_local(map_xanims);
    weapons.resolve_sz_xanim_edges(&xanims);
    let eager_weapon_xanims =
        std::env::var_os("IW4L_EAGER_WEAPON_XANIMS").is_some_and(|v| v != "0" && v != "false");
    if eager_weapon_xanims {
        let weapon_clip_indices = weapons.bound_weapon_xanim_indices();
        load_pool().install(|| {
            use rayon::prelude::*;
            weapon_clip_indices.par_iter().copied().for_each(|index| {
                let _ = xanims.clip_at(index);
            });
        });
    }
    weapons.complete_alternate_raise_times(&xanims);
    weapons.resolve_notetrack_actions(&xanims);
    player_anim_sources.bind_leaves(&xanims);
    let gap_lines: Vec<String> = gaps
        .iter()
        .map(|gap| match gap.addr {
            Some(addr) => format!("lane gap [{addr}]: {}", gap.reason),
            None => format!("lane gap: {}", gap.reason),
        })
        .collect();
    fpv_meshes.absorb(map_fpv);
    fpv_meshes.set_map_namespace(map_namespace);

    world_weapons.seal_identity();
    weapons.resolve_world_model_edges(&world_weapons);

    materials.promote_fallback_tables();
    materials.absorb_feature_variant_donors();
    materials.reroute_stub_materials();

    let mut global = materials;
    for CommonMaterialDonor {
        materials,
        mut scene,
    } in material_donors.iter().cloned()
    {
        let linked = global.absorb_asset_population_host_materials_win(materials);
        scene.remap_walk_materials(&linked);
        let before_runtime = common_scene_models.len().saturating_sub(1);
        common_scene_models.insert(before_runtime, scene);
    }
    let atlas_worlds = match atlas_worlds::absorb_atlas_worlds(
        &mut world,
        &mut global,
        atlas_walks,
        atlas_worlds::AtlasGeometry {
            space: atlas_space,
            doors: atlas_doors,
            replacements: atlas_replacements,
            trims: atlas_trims,
        },
        &mut atlas_report,
    ) {
        Ok(worlds) => worlds,
        Err(error) => return MatchLoadOutcome::Refused(error),
    };
    let provisional_map_ids: Vec<usize> = (0..global.materials.len()).collect();
    let mut scene_names = scripts.asset_names();
    scene_names.extend(facts.objective_visuals.model_names().map(str::to_owned));
    let mut host_script_models = asset_world::MapXModelSceneCatalog::default();
    let script_models = scripts.script_models();
    for mut scene in common_scene_models {
        if map_family != asset_core::FamilyId::IW4 && scene.iter().any(|(_, asset)| matches!(asset, asset_world::MapXModelSceneAsset::Captured { family, .. } if *family == asset_core::FamilyId::IW4)) {
            scene.retain_family(asset_core::FamilyId::IW4);
            scene.retain_names(&script_models);
            host_script_models.absorb_captured(scene);
            continue;
        }
        scene.retain_family(map_family);
        scene.retain_names(&scene_names);
        world.map_xmodel_scene_assets.absorb_captured(scene);
    }
    world
        .map_xmodel_scene_assets
        .absorb_captured(host_script_models);
    global.promote_fallback_tables();
    global.absorb_feature_variant_donors();
    global.reroute_stub_materials();
    let (mut global, finalized_ids) = global.publish();
    let map_ids = provisional_map_ids
        .into_iter()
        .map(|id| finalized_ids.get(id).copied().flatten())
        .collect::<Vec<_>>();

    // The donors first, and only then the plan that claims the same names
    // they do. Its claims are resolved against the catalog they leave behind
    // rather than against the one it was built from, which is why it waited.
    for pending in donor_images {
        let job = pending.job;
        let (label, batch) = pending.join().await;
        merge_image_batch(&mut global, label, batch, job, &mut report);
    }
    if let Some(held) = common_images
        && let Some(pending) = held.prune_then_enqueue(&mut global, &progress, &mut report)
    {
        let job = pending.job;
        let (label, batch) = pending.join().await;
        merge_image_batch(&mut global, label, batch, job, &mut report);
    }
    // Only image payloads and world/model links remain mutable from here.
    let early_programs = if let Some(draw) = &world.draw {
        match crate::prepared_world::start_early_programs(
            &global,
            &progress,
            !draw.atlas_doors.is_empty(),
        ) {
            Ok(work) => Some(work),
            Err(error) => return MatchLoadOutcome::Refused(error),
        }
    } else {
        None
    };
    if zone_ff.is_ok() {
        let stage = progress.begin_scoped(StageId::Images, "merged", None);
        let decoded = asset_material::decode_material_color_maps(
            &image_trees,
            &mut global,
            &stage,
            load_pool(),
        );
        stage.finish_from(&decoded);
    }
    if let Some(draw) = world.draw.as_mut() {
        world.dynamic_light = resolve_world_lights(
            draw,
            &mut global,
            &common_light_defs,
            map_namespace,
            &image_trees,
            &progress,
        );
    }
    asset_material::decode_in_zone_builtin_images(&mut global);
    if zone_ff.is_ok() {
        let stage = progress.begin_scoped(StageId::Images, "tracers", None);
        let decoded = asset_material::material_images::decode_images_for_keys(
            &image_trees,
            &mut global,
            common_tracers.material_keys(),
            &stage,
            load_pool(),
        );
        stage.finish_from(&decoded);
    }
    world.fx.absorb(common_fx);
    world.fx_models.absorb(common_fx_models);
    world.fx.absorb_missing(seed_fx);
    world.fx_models.keep_referenced(&world.fx.model_hints());
    world.fx.resolve_model_edges(&world.fx_models);
    weapons.resolve_combat_fx(&world.fx, &common_tracers);
    weapons.stamp_projectile_model_edges(
        &projectile_meshes,
        asset_core::ZoneOwner::intern(&zone_name),
    );
    weapons.resolve_projectile_fx_edges(&world.fx);
    MatchMaterialLinker {
        materials: &global,
        world: &mut world,
        weapons: &mut weapons,
        tracers: &mut common_tracers,
    }
    .resolve(
        &mut bodies,
        &mut world_weapons,
        &mut fpv_meshes,
        &mut projectile_meshes,
    );
    // Bind rigs and tracks to the finished mesh publication, after material linking.
    let fpv_meshes = Arc::new(fpv_meshes.publish());
    weapons.resolve_fpv_mesh_edges(&fpv_meshes);
    let bodies = Arc::new(bodies.publish());
    let xanims = Arc::new(xanims.publish());
    let mut soldiers = asset_game::SoldierPresentations::prepare(
        &bodies,
        &fpv_meshes,
        &player_anim_sources,
        &xanims,
    );
    for character in &characters {
        if let Err(error) = soldiers.add_character(
            character.client,
            character.world,
            character.kit.clone(),
            &player_anim_sources,
            character_performances
                .get(&(character.client, character.world))
                .cloned(),
        ) {
            return MatchLoadOutcome::Refused(format!(
                "scene character {}: {error}",
                character.client
            ));
        }
    }
    if profile == asset_core::RuntimeProfile::Campaign {
        weapons.resolve_script_viewmodels(&fpv_meshes, &xanims, &scripts.script_viewmodels());
    } else {
        weapons.resolve_fpv_soldiers(&fpv_meshes, &soldiers);
        weapons.resolve_fpv_assemblies(&fpv_meshes, &xanims);
    }
    decode_fx_colour_maps(&world.fx, &mut global, &image_trees, &progress);
    world.family_impact_fx = seed_impact_fx;
    if world.impact_fx.is_none() {
        world.impact_fx = world
            .family_impact_fx
            .iter()
            .find(|table| Some(table.namespace) == map_namespace)
            .cloned()
            .or(common_impact);
    }
    let prepared_map = PreparedMap {
        content: Arc::clone(&world.map_content),
        zone: zone_name,
        namespace: map_namespace,
        spawns: dm_spawns,
        facts,
        gaps: PreparedGaps { lines: gap_lines },
    };
    let mut fx = std::mem::take(&mut world.fx).publish();
    fx.set_map_namespace(map_family);
    let destructible_death =
        crate::stamp_match_destructible_death(&xanims, &world.map_xmodel_scene_assets);
    if profile == asset_core::RuntimeProfile::Campaign
        && let Ok(path) = &zone_ff
    {
        if let Some(catalog) = &mut campaign_hud {
            match asset_game::load_menu_catalog(path) {
                Ok(part) => {
                    Arc::make_mut(&mut catalog.0).absorb(part);
                }
                Err(_) => (),
            }
        }
        match load_localize_catalog_in_lane(path) {
            Ok(localize) => strings.absorb_in_namespace(asset_core::FamilyId::IW4, localize),
            Err(_) => (),
        }
    }
    if let Some(work) = early_programs {
        world.early_programs = match work.finish(&mut world, &map_ids, pack_key.as_deref()).await {
            Ok(work) => Some(work),
            Err(error) => return MatchLoadOutcome::Refused(error),
        };
    }
    if progress.is_canceled() {
        return MatchLoadOutcome::Canceled;
    }
    let (sound, script_sound_aliases, script_sound_channels) = match (games, sound_path) {
        (Some(games), Ok(path)) => {
            let sources = if profile == expected_sound_profile {
                sound_task.expect("sound gather task").await
            } else {
                drop(sound_task);
                asset_audio::gather_sound_sources_for_profile(&games, &path, profile, |ns| {
                    families.enabled(ns.as_str())
                })
            };
            let map = sound.unwrap_or_else(|| Err("the map zone never opened".into()));
            let bank = match asset_audio::compose_sound_bank(
                sources,
                requested_zone,
                map_namespace.expect("prepared map family"),
                map,
            ) {
                Ok(bank) => bank,
                Err(error) => return MatchLoadOutcome::Refused(error),
            };
            let (iwd, lines) = match sound_iwd_task.expect("sound index task").await {
                Ok(opened) => opened,
                Err(error) => return MatchLoadOutcome::Refused(error),
            };
            for line in lines {
                diag::info!(Audio, "{line}");
            }
            if asset_transport::iwpack::recording() {
                let stage = progress.begin_scoped(StageId::Audio, "cook streams", None);
                if let Err(error) = asset_audio::cook_map_streams(&bank.catalog, &iwd, &stage) {
                    stage.fail();
                    return MatchLoadOutcome::Refused(error);
                }
                stage.done();
            } else if asset_transport::iwpack::selected_pack_active() {
                if let Err(error) = asset_audio::validate_cooked_media(&bank.catalog, &iwd) {
                    return MatchLoadOutcome::Refused(error);
                }
            }
            let gaps = bank.gaps.len();
            let aliases = Some(bank.catalog.script_alias_looping());
            let channels = bank
                .catalog
                .channels_in(asset_core::FamilyId::IW4)
                .map(|channels| {
                    channels
                        .iter()
                        .map(|channel| channel.name.clone())
                        .collect()
                });
            (
                Some(Ok(crate::PreparedSoundBank {
                    catalog: Arc::new(bank.catalog),
                    iwd: Arc::new(iwd),
                    gaps,
                })),
                aliases,
                channels,
            )
        }
        _ => (
            Some(Err(
                "no launch identity or map path to compose the sound bank".into(),
            )),
            None,
            None,
        ),
    };
    if progress.is_canceled() {
        return MatchLoadOutcome::Canceled;
    }
    diag::trim_allocator_memory();
    let prepared = PreparedMatch {
        campaign_hud,
        profile,
        ui_images,
        scripts,
        fx,
        world,
        materials: crate::MatchMaterials {
            population: Arc::new(global),
            map_ids,
            common_profile_id,
            products_id: NEXT_PRODUCTS_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        },
        clip: clip.map(Arc::new),
        atlas_worlds,
        weapons: Arc::new(weapons.publish()),
        fpv_meshes,
        bodies,
        soldiers,
        world_weapons: world_weapons.publish(),
        projectile_meshes: projectile_meshes.publish(),
        xanims,
        destructible_death,
        player_anim_sources,
        tracers: common_tracers.publish(),
        strings,
        prepared_map,
        pen_table: common_pen_table,
        pen_table_loaded: common_pen_loaded,
        lochit_table: common_lochit_table,
        sound,
        script_sound_aliases,
        script_sound_channels,
    };
    MatchLoadOutcome::Ready(Box::new(prepared))
}

fn resolve_world_lights(
    draw: &mut WorldDraw,
    global: &mut asset_material::MaterialDefinitions,
    common_light_defs: &[asset_world::CapturedLightDef],
    map_namespace: Option<asset_core::FamilyId>,
    image_trees: &asset_transport::NamespaceTrees,
    progress: &LoadProgress,
) -> Option<asset_world::ResolvedLightDef> {
    asset_world::resolve_primary_light_attenuation(draw, global, common_light_defs);
    let dynamic_light_name =
        (map_namespace == Some(asset_core::FamilyId::IW4)).then_some("light_dynamic");
    let dynamic_light = dynamic_light_name.and_then(|name| {
        asset_world::resolve_named_light_def(name, &draw.light_defs, common_light_defs, global)
    });
    let (ordinal, source) = asset_world::resolve_outdoor_image(
        draw.outdoor_image_name.as_deref(),
        map_namespace?,
        global,
    );
    draw.outdoor_image = ordinal;
    if source == "$outdoor" && draw.outdoor_image_name.is_none() {
        draw.outdoor_image_name = Some("$outdoor".into());
    }
    {
        let mut requested: Vec<(usize, u8)> = draw
            .primary_lights
            .iter()
            .filter_map(|light| Some((light.attenuation_image?, light.attenuation_sampler)))
            .collect();
        if let Some(dynamic) = dynamic_light
            && let Some(image) = dynamic.attenuation_image
        {
            requested.push((image, dynamic.attenuation_sampler));
        }
        let stage = progress.begin_scoped(StageId::Images, "attenuation", None);
        let decoded = asset_material::decode_catalog_images_from_iwd(
            image_trees,
            global,
            requested,
            &stage,
            load_pool(),
        );
        stage.finish_from(&decoded);
    }

    asset_world::resolve_primary_light_attenuation(draw, global, common_light_defs);
    let resolved_dynamic = dynamic_light_name.and_then(|name| {
        asset_world::resolve_named_light_def(name, &draw.light_defs, common_light_defs, global)
    });
    let dynamic_decoded = resolved_dynamic
        .and_then(|light| light.attenuation_image)
        .is_some_and(|index| {
            global
                .images
                .get(index)
                .is_some_and(|image| image.decoded.is_some())
        });
    let dynamic_light =
        resolved_dynamic.filter(|light| dynamic_decoded && light.falloff_image_width.is_some());
    dynamic_light
}

struct MatchMaterialLinker<'a> {
    materials: &'a asset_material::MaterialDefinitions,
    world: &'a mut PreparedWorld,
    weapons: &'a mut WeaponBuild,
    tracers: &'a mut asset_game::TracerCatalog,
}

impl MatchMaterialLinker<'_> {
    fn resolve(
        self,
        bodies: &mut asset_model::BodyMeshBuild,
        world_weapons: &mut WorldWeaponBuild,
        fpv_meshes: &mut FpvMeshBuild,
        projectile_meshes: &mut ProjectileMeshBuild,
    ) {
        let Self {
            materials,
            world,
            weapons,
            tracers,
        } = self;

        world.fx_models.resolve_materials(materials);
        weapons.resolve_hud_material_edges(materials);
        if let Some(glass) = world.fx_glass.as_mut() {
            glass.resolve_material_edges(materials);
        }
        crate::AssetGraphLinker {
            materials,
            tracers,
            fx: &mut world.fx,
        }
        .resolve_after_absorb(
            None,
            Some(bodies),
            Some(world_weapons),
            None,
            Some(fpv_meshes),
            Some(projectile_meshes),
        );
    }
}

fn decode_fx_colour_maps(
    fx: &FxCatalog,
    global: &mut asset_material::MaterialDefinitions,
    image_trees: &asset_transport::NamespaceTrees,
    progress: &LoadProgress,
) {
    let missing: Vec<asset_core::MaterialKey> = fx
        .unique_bound_hints()
        .into_iter()
        .chain(fx.unique_decal_mark_hints())
        .filter(|(index, _)| !asset_game::color_decoded_in_catalog(global, *index))
        .filter_map(|(index, _)| {
            let material = global.materials.get(index)?;
            Some(asset_core::MaterialKey {
                namespace: material.namespace,
                name: material.name.as_str().to_owned(),
            })
        })
        .collect();
    if !missing.is_empty() {
        let stage = progress.begin_scoped(StageId::Images, "fx_elem", None);
        let decoded = asset_material::material_images::decode_images_for_keys(
            image_trees,
            global,
            missing,
            &stage,
            load_pool(),
        );
        stage.finish_from(&decoded);
    }
}

const FACTION_TABLE: &str = "mp/factionTable.csv";
const IW4_ALLIES_CHARSET: &str = "us_army";
const IW4_AXIS_CHARSET: &str = "opforce_composite";

fn foreign_faction_rows(
    scripts: &mut crate::ScriptSources,
    teams: &asset_game::MapTeamSettings,
) -> bool {
    let allies = faction_cells(
        &teams.allies_strings,
        teams.allies_name.as_ref(),
        teams.allies.as_ref(),
        teams.allies_color,
    );
    let axis = faction_cells(
        &teams.axis_strings,
        teams.axis_name.as_ref(),
        teams.axis.as_ref(),
        teams.axis_color,
    );
    scripts.set_table_cells(FACTION_TABLE, IW4_ALLIES_CHARSET, &allies)
        & scripts.set_table_cells(FACTION_TABLE, IW4_AXIS_CHARSET, &axis)
}

fn faction_cells(
    strings: &asset_game::FactionStrings,
    short_name: Option<&asset_core::AssetKey>,
    icon: Option<&asset_core::AssetKey>,
    color: Option<[f32; 3]>,
) -> Vec<(usize, String)> {
    let mut cells: Vec<(usize, String)> = [
        (1, strings.name.clone()),
        (2, short_name.map(|k| k.logical_name().to_owned())),
        (3, strings.eliminated.clone()),
        (4, strings.forfeited.clone()),
        (5, icon.map(asset_core::AssetKey::display)),
    ]
    .into_iter()
    .filter_map(|(column, value)| Some((column, value?)))
    .collect();
    if let Some(rgb) = color {
        cells.extend((14..).zip(rgb.map(|c| c.to_string())));
    }
    cells
}
