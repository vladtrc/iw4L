use super::*;

static NEXT_COMMON_PROFILE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommonKey {
    pub(super) runtime: Option<PathBuf>,
    pub(super) foreign: Option<PathBuf>,
    source_revision: u64,
    collision_adapter_version: u32,
    families: frame::AssetFamilies,
    profile: asset_core::RuntimeProfile,
}

impl CommonKey {
    pub(super) fn for_match(
        zone_ff: Option<&Path>,
        runtime: Option<&Path>,
        report: &mut Vec<String>,
        families: frame::AssetFamilies,
        profile: asset_core::RuntimeProfile,
    ) -> Self {
        let source_revision =
            games_root().map_or(0, |games| asset_transport::installation_revision(&games.0));
        Self {
            collision_adapter_version: asset_world::COLLISION_ADAPTER_VERSION,
            source_revision,
            runtime: runtime.map(Path::to_path_buf),
            foreign: if profile == asset_core::RuntimeProfile::Campaign {
                None
            } else {
                resolve_foreign_material_donor(zone_ff, runtime, report, families.clone())
            },
            families,
            profile,
        }
    }
}

impl std::fmt::Display for CommonKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.runtime {
            Some(path) => write!(f, "{}", path.display())?,
            None => write!(f, "<no runtime {}>", self.profile.common_zone())?,
        }
        if let Some(foreign) = &self.foreign {
            write!(f, " + {}", foreign.display())?;
        }
        Ok(())
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct CommonMaterialDonor {
    pub(super) materials: MaterialCatalog,
    pub(super) scene: asset_world::MapXModelSceneCatalog,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct CommonProducts {
    pub(super) campaign_hud: Option<crate::CampaignHudCatalog>,
    pub(super) scripts: crate::ScriptSources,
    pub(super) material_seed: MaterialCatalog,
    pub(super) map_payloads: super::map_common_payloads::MapCommonPayloads,
    pub(super) scene_models: Vec<asset_world::MapXModelSceneCatalog>,
    pub(super) light_defs: Arc<Vec<asset_world::CapturedLightDef>>,
    pub(super) pen_table: weapon_iw4::PenetrationDepthTable,
    pub(super) pen_table_loaded: bool,
    pub(super) lochit_table: Option<[f32; weapon_iw4::HITLOC_COUNT]>,
    pub(super) tracers: asset_game::TracerCatalog,
    pub(super) teamsets: Arc<std::collections::HashMap<String, asset_game::MapTeamSettings>>,
    pub(super) film_visions: Arc<
        std::collections::BTreeMap<
            String,
            Result<asset_world::FilmVision, asset_world::FilmVisionParseError>,
        >,
    >,
    pub(super) weapons: WeaponBuild,
    pub(super) fpv_meshes: FpvMeshBuild,
    pub(super) world_weapons: WorldWeaponBuild,
    pub(super) projectile_meshes: ProjectileMeshBuild,
    pub(super) xanims: XAnimBuild,
    pub(super) fx: FxCatalog,
    pub(super) fx_models: asset_game::FxModelCatalog,
    pub(super) impact_fx: Option<asset_game::OwnedFxImpactTable>,
    pub(super) seed_xanims: XAnimBuild,
    pub(super) seed_fx: FxCatalog,
    pub(super) seed_impact_fx: Arc<Vec<asset_game::OwnedFxImpactTable>>,
    pub(super) material_donors: Arc<Vec<CommonMaterialDonor>>,
    pub(super) strings: LocalizeCatalog,
}

pub struct CommonSet {
    pub(super) ui_images: asset_material::UiImagePublication,
    pub(super) id: u64,
    pub(super) products: CommonProducts,
    pub(super) packed_plan_remap: Option<std::collections::HashMap<u64, u64>>,
    donor_started: std::sync::atomic::AtomicBool,
    donor_plans: Vec<(&'static str, HeldImagePlan)>,
    pub(super) fpv_plan: Option<ImageDemandPlan>,
}

impl CommonSet {
    // Keep the claims and source recipes, not the decoded CPU images. Each
    // match owns its batches; disk-cache misses can still decode from source.
    pub(super) fn start_donor_images(&self, progress: &LoadProgress) -> Vec<PendingImages> {
        let replay = self
            .donor_started
            .swap(true, std::sync::atomic::Ordering::Relaxed);
        self.donor_plans
            .iter()
            .map(|(namespace, held)| {
                HeldImagePlan {
                    label: held.label,
                    plan: held.plan.clone(),
                    job: if replay {
                        load_jobs::open(JobKind::ImageDecode)
                            .namespace(namespace)
                            .canonical(held.label)
                            .items(held.plan.canonical_variants() as u64)
                            .plan_ready()
                    } else {
                        held.job
                    },
                }
                .enqueue(progress)
            })
            .collect()
    }
}

struct CommonFlight {
    pub(super) key: CommonKey,
    selection: u64,
    set: async_lock::OnceCell<Result<Arc<CommonSet>, String>>,
}

static COMMON: std::sync::Mutex<Option<Arc<CommonFlight>>> = std::sync::Mutex::new(None);

struct FlightGuard(Option<Arc<CommonFlight>>);

impl Drop for FlightGuard {
    fn drop(&mut self) {
        let Some(flight) = self.0.take() else {
            return;
        };
        let mut slot = COMMON.lock().unwrap_or_else(|poison| poison.into_inner());
        if slot
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &flight))
        {
            *slot = None;
        }
        drop(slot);
        let _ = flight.set.set_blocking(Err(format!(
            "common set for {} was not prepared",
            flight.key
        )));
    }
}

pub(super) async fn ensure_common(
    key: CommonKey,
) -> Result<(Arc<CommonSet>, &'static str), String> {
    let selection = asset_transport::iwpack::selection_id();
    let (flight, reach) = {
        let mut slot = COMMON.lock().unwrap_or_else(|poison| poison.into_inner());
        match slot.as_ref() {
            Some(flight) if flight.key == key && flight.selection == selection => {
                let reach = if flight.set.get().is_some() {
                    "reused"
                } else {
                    "joined in flight"
                };
                (Arc::clone(flight), reach)
            }
            _ => {
                let flight = Arc::new(CommonFlight {
                    key: key.clone(),
                    selection,
                    set: async_lock::OnceCell::new(),
                });
                if let Some(previous) = slot.replace(Arc::clone(&flight)) {
                    diag::info!(World, "common set: {} replaced by {key}", previous.key);
                }
                let running = Arc::clone(&flight);
                spawn_load(async move {
                    let mut guard = FlightGuard(Some(running));
                    let set = prepare_common(key).await;
                    if let Some(flight) = guard.0.take() {
                        let _ = flight.set.set(set).await;
                    }
                })
                .detach();
                (flight, "prepared")
            }
        }
    };
    diag::info!(World, "common set: {reach} for {}", flight.key);
    match flight.set.wait().await {
        Ok(set) => Ok((Arc::clone(set), reach)),
        Err(error) => Err(error.clone()),
    }
}

pub struct ShellCommon {
    pub player_defaults_config: Option<String>,
    pub challenges: Option<crate::script_sources::ScriptTable>,
    pub player_schemas:
        std::collections::BTreeMap<String, Arc<asset_core::structured_data::DefinitionSet>>,
    pub ui_images: asset_material::UiImagePublication,
    pub weapons: asset_game::EditorWeaponCatalog,
    pub strings: LocalizeCatalog,
    pub tables: Vec<(asset_core::FamilyId, asset_game::CapturedStringTable)>,
    pub report: Vec<String>,
}

/// Release the cached `CommonSet` after a match has cloned its products so the
/// duplicate `CommonProducts` (~600–900 MiB) is not retained during gameplay.
/// Set `IW4L_KEEP_COMMON_CACHE=1` to keep it resident for fast back-to-back map swaps.
pub(super) fn evict_common_after_handoff() {
    if std::env::var_os("IW4L_KEEP_COMMON_CACHE").is_some() {
        return;
    }
    let mut slot = COMMON.lock().unwrap_or_else(|poison| poison.into_inner());
    *slot = None;
}

/// Kick off `prepare_common` in the background so it overlaps with synchronous
/// startup work (such as `load_ui_menu_catalog`) before the match task starts.
pub fn prewarm_match_common(
    zone_ff: Option<PathBuf>,
    common_mp: Option<PathBuf>,
    families: frame::AssetFamilies,
) {
    let mut ignored_report = Vec::new();
    let key = CommonKey::for_match(
        zone_ff.as_deref(),
        common_mp.as_deref(),
        &mut ignored_report,
        families,
        asset_core::RuntimeProfile::Multiplayer,
    );
    spawn_load(async move {
        let _ = ensure_common(key).await;
    })
    .detach();
}

/// Open a zone for shell capture without entering the match common flight or
/// retaining the zone image after the walk.
fn shell_zone(
    path: &Path,
    expected: Option<asset_core::FamilyId>,
    startup: bool,
    progress: &LoadProgress,
    seed: &mut MaterialCatalog,
    report: &mut Vec<String>,
) -> Option<(asset_core::FamilyId, crate::ShellZoneCapture)> {
    let stage = progress.begin_scoped(StageId::CommonAssets, "shell zone", None);
    let opened = open_zone_shared(path);
    finish_zone_open(stage, &opened);
    let image = match opened {
        Ok(image) => image,
        Err(error) => {
            report.push(format!("shell CAC: {}: {error}", path.display()));
            return None;
        }
    };
    if expected.is_some_and(|family| family != image.game) {
        report.push(format!(
            "shell CAC: {}: unexpected family {}",
            path.display(),
            image.game.as_str()
        ));
        return None;
    }
    let Some(selected) = lane(image.game) else {
        report.push(format!(
            "shell CAC: zone lane not installed: {}",
            image.game.as_str()
        ));
        return None;
    };
    let mut census =
        selected.load_shell_zone(path, &image, progress, startup, std::mem::take(seed));
    *seed = std::mem::take(&mut census.material_population);
    report.append(&mut census.report);
    Some((image.game, census))
}

#[derive(Default)]
struct ShellFamilyWalk {
    startup: MaterialCatalog,
    donor: MaterialCatalog,
    tables: Vec<CommonTables>,
    capture: Option<(asset_core::FamilyId, crate::ShellZoneCapture)>,
    report: Vec<String>,
}

fn walk_shell_family(
    games: &asset_transport::GamesRoot,
    anchor: Option<&Path>,
    family: asset_core::FamilyId,
    planner: crate::CommonSourcePlanner,
    shared_seed: Option<&mut MaterialCatalog>,
    progress: &LoadProgress,
) -> ShellFamilyWalk {
    let mut result = ShellFamilyWalk::default();
    let plan = match planner(games, anchor) {
        Ok(plan) => plan,
        Err(error) => {
            result
                .report
                .push(format!("shell {}: {error}", family.as_str()));
            return result;
        }
    };
    result.report.extend(plan.report);
    for source in plan.startup {
        if let Some((owner, capture)) = shell_zone(
            &source.path,
            None,
            true,
            progress,
            &mut result.startup,
            &mut result.report,
        ) && source.collect_tables
        {
            result
                .tables
                .push(CommonTables::capture(Some(owner), capture.cac_tables));
        }
    }
    let seeded = shared_seed.is_some();
    let materials = if let Some(seed) = shared_seed {
        seed.absorb_missing_reals(std::mem::take(&mut result.startup));
        seed
    } else {
        &mut result.donor
    };
    if let Some(path) = plan.common.as_deref()
        && let Some((owner, mut census)) = shell_zone(
            path,
            Some(family),
            false,
            progress,
            materials,
            &mut result.report,
        )
    {
        for table in &result.tables {
            if table.owner() == Some(owner) {
                census.weapons.apply_stats_tables(&table.tables);
            }
        }
        result.tables.push(CommonTables::capture(
            Some(owner),
            std::mem::take(&mut census.cac_tables),
        ));
        if !seeded {
            match asset_game::supplemental_weapon_tables(owner, games) {
                Ok(extra) => {
                    result.report.extend(extra.report);
                    census.weapons.apply_stats_tables(&extra.tables);
                    result
                        .tables
                        .push(CommonTables::capture(Some(owner), extra.tables));
                }
                Err(error) => result.report.push(error.into()),
            }
        }
        result.capture = Some((owner, census));
    }
    result
}

/// Shell publication owns only menu data. Temporary CAC model/animation
/// evidence is needed for the same native dependency and camouflage checks
/// as a match, but no match materials, geometry, FX, or image plans survive.
pub async fn load_shell_common(games: asset_transport::GamesRoot) -> Result<ShellCommon, String> {
    if asset_transport::iwpack::selected_pack_active()
        || asset_transport::iwpack::strict_requested()
    {
        return Err(
            "shell CAC requires source mode; selected map packs do not contain shell products"
                .into(),
        );
    }
    let started = std::time::Instant::now();
    let progress = LoadProgress::default();
    let profile = asset_core::RuntimeProfile::Multiplayer;
    let mut report = Vec::new();
    let anchor = match find_common_mp_for_envelope(&games, fastfile_iw4::ZONE_VERSION_PC) {
        Ok(found) => Some(found.path),
        Err(error) => {
            report.push(format!("CAC iw4: {error}"));
            None
        }
    };
    let localize = {
        let anchor = anchor.clone();
        let progress = progress.clone();
        let games = games.clone();
        spawn_load(async move {
            let mut report = Vec::new();
            let strings = if let Some(path) = anchor {
                let stage = progress.begin(StageId::Localization, None);
                let strings =
                    load_localized_strings_for_root(&games, &path, &mut report, &stage, profile);
                stage.done();
                strings
            } else {
                LocalizeCatalog::default()
            };
            (strings, report)
        })
    };
    let archives = {
        let games = games.clone();
        spawn_load(async move {
            let mut images = asset_material::UiImageBuild::default();
            let error = images.retain_archives(&games).err();
            (images, error)
        })
    };
    // Ordinary donors have independent material identities; overlap their
    // walks with the ordered seed/runtime walk. Join in registration order,
    // not completion order, to retain the same publication precedence.
    let ordinary_walks: Vec<_> = crate::common_source_families()
        .filter_map(|(family, policy)| {
            if policy.material_seed.is_some() {
                return None;
            }
            let planner = policy.supplemental?;
            let games = games.clone();
            let anchor = anchor.clone();
            let progress = progress.clone();
            Some(spawn_load(async move {
                walk_shell_family(&games, anchor.as_deref(), family, planner, None, &progress)
            }))
        })
        .collect();
    let mut seed = MaterialCatalog::default();
    seed.set_shell_metadata();
    let mut startup_scripts = crate::ScriptSources::default();
    let mut startup_tables = CommonTables::default();
    if let Some(anchor) = anchor.as_deref() {
        for zone in profile.startup_zones() {
            match find_runtime_zone(&games, anchor, zone) {
                Ok(found) => {
                    if let Some((family, capture)) =
                        shell_zone(&found.path, None, true, &progress, &mut seed, &mut report)
                    {
                        startup_scripts.overlay(capture.scripts);
                        if *zone == "code_post_gfx_mp" {
                            startup_tables =
                                CommonTables::capture(Some(family), capture.cac_tables);
                        }
                    }
                }
                Err(error) => report.push(format!("shell startup {zone}: {error}")),
            }
        }
    }

    let mut captures = Vec::new();
    let mut supplemental_tables = Vec::new();
    let mut donors = Vec::new();
    // Seed-family material identities must be available before runtime capture.
    for (family, policy) in crate::common_source_families() {
        let Some(planner) = policy.material_seed else {
            continue;
        };
        let source = walk_shell_family(
            &games,
            anchor.as_deref(),
            family,
            planner,
            Some(&mut seed),
            &progress,
        );
        captures.extend(source.capture);
        supplemental_tables.extend(source.tables);
        report.extend(source.report);
    }

    let (runtime_family, mut runtime) = anchor
        .as_deref()
        .and_then(|path| shell_zone(path, None, false, &progress, &mut seed, &mut report))
        .map_or(
            (None, crate::ShellZoneCapture::default()),
            |(family, capture)| (Some(family), capture),
        );
    let mut scripts = runtime.scripts;
    scripts.overlay(startup_scripts);
    let mut weapons = runtime.weapons;
    weapons.apply_stats_tables(&startup_tables.tables);
    let mut fpv = runtime.fpv;
    let mut world = runtime.world_weapons;
    let mut zone_images = Vec::new();
    if let Some(family) = runtime_family {
        zone_images.push((family, runtime.ui_images));
    }
    for walk in ordinary_walks {
        let source = walk.await;
        seed.absorb_asset_population(source.startup);
        donors.push(source.donor);
        captures.extend(source.capture);
        supplemental_tables.extend(source.tables);
        report.extend(source.report);
    }
    captures.sort_by_key(|(family, _)| {
        (
            crate::common_source_family(*family)
                .expect("installed source policy")
                .publication_order,
            *family,
        )
    });
    let mut compilers = Vec::new();
    for (family, census) in captures {
        weapons.absorb(census.weapons);
        fpv.absorb(census.fpv);
        world.absorb(census.world_weapons);
        zone_images.push((family, census.ui_images));
        compilers.extend(census.preparation);
    }
    for compiler in compilers {
        report.extend(compiler.compile(&mut weapons, &mut seed, &mut fpv, &mut world));
    }
    supplemental_tables.sort_by_key(|source| {
        source.owner().map(|family| {
            (
                crate::common_source_family(family)
                    .expect("installed table owner")
                    .publication_order,
                family,
            )
        })
    });
    let tables: Vec<_> = [
        startup_tables,
        CommonTables::capture(runtime_family, std::mem::take(&mut runtime.cac_tables)),
    ]
    .into_iter()
    .chain(supplemental_tables)
    .flat_map(CommonTables::into_owned)
    .collect();
    for (namespace, policy) in asset_game::weapon_policies() {
        if let Some(model) = policy.camouflage.model
            && let Some((_, table)) = tables.iter().find(|(ns, table)| {
                *ns == namespace && table.name.eq_ignore_ascii_case(model.table)
            })
        {
            weapons.prepare_model_camouflages(namespace, table, &seed, &fpv);
        }
        if let Some(material) = policy.camouflage.materials {
            let options = tables
                .iter()
                .find(|(ns, t)| *ns == namespace && t.name.eq_ignore_ascii_case(material.options));
            let choices = tables
                .iter()
                .find(|(ns, t)| *ns == namespace && t.name.eq_ignore_ascii_case(material.choices));
            if let (Some((_, options)), Some((_, choices))) = (options, choices) {
                weapons.prepare_material_camouflages(
                    namespace, options, choices, &mut seed, &fpv, &world,
                );
            }
        }
    }
    weapons.set_family_tables(tables.clone());
    let _ = weapons.prepare_configurations();
    weapons.resolve_fpv_mesh_edges(&fpv);
    weapons.resolve_world_model_edges(&world);
    drop(fpv);
    drop(world);

    let (mut ui_images, archive_error) = archives.await;
    if let Some(error) = archive_error {
        report.push(format!("UI archives: {error}"));
    }
    ui_images.retain_materials(&seed);
    for donor in donors {
        ui_images.retain_materials(&donor);
    }
    drop(seed);
    for (family, images) in zone_images {
        ui_images.zone_images(family, images);
    }
    let weapons = weapons.publish_for_editor();
    for family in weapons.weapon_families().families() {
        if let Some(id) = family.base
            && let Some(image) = weapons.hud_icon_image_of(id)
            && !family.image.is_empty()
        {
            ui_images.preview_fallback(family.key.namespace, &family.image, image);
        }
    }
    let (strings, localize_report) = localize.await;
    report.extend(localize_report);
    report.push(format!(
        "shell CAC prepared in {:.0}ms",
        started.elapsed().as_secs_f64() * 1000.0
    ));
    let counts = asset_core::families()
        .iter()
        .map(|family| {
            let id = family.id();
            format!("{}={}", id.as_str(), weapons.namespace_count(id))
        })
        .collect::<Vec<_>>()
        .join(" ");
    report.push(format!(
        "CAC: shell-only {}; weapons={} ({counts}) tables={}",
        anchor.as_deref().map_or_else(
            || "<no runtime common_mp>".into(),
            |p| p.display().to_string()
        ),
        weapons.len(),
        tables.len(),
    ));
    for owner in asset_core::families().iter() {
        let id = owner.id();
        let families = weapons.weapon_families();
        let offered: Vec<_> = families
            .offered()
            .filter(|family| family.key.namespace == id)
            .collect();
        let excluded: Vec<_> = families
            .excluded()
            .iter()
            .filter(|(key, _)| key.split_once(':').is_some_and(|(ns, _)| ns == id.as_str()))
            .collect();
        report.push(format!(
            "CAC {} families: {} offered ({} primary, {} secondary, {} lethal, {} tactical); {} excluded: {:?}",
            id.as_str(),
            offered.len(),
            offered.iter().filter(|f| f.slot == asset_game::FamilySlot::Primary).count(),
            offered.iter().filter(|f| f.slot == asset_game::FamilySlot::Secondary).count(),
            offered.iter().filter(|f| f.slot == asset_game::FamilySlot::Lethal).count(),
            offered.iter().filter(|f| f.slot == asset_game::FamilySlot::Tactical).count(),
            excluded.len(),
            excluded,
        ));
    }
    for (namespace, table) in &tables {
        report.push(format!(
            "CAC {}: {} rows={}",
            namespace.as_str(),
            table.name,
            table.rows
        ));
    }
    Ok(ShellCommon {
        player_defaults_config: scripts.config("mp/stats_init.cfg").map(str::to_owned),
        challenges: scripts.tables().get("mp/allchallengestable.csv").cloned(),
        player_schemas: scripts.schemas().clone(),
        ui_images: ui_images.publish(),
        weapons,
        strings,
        tables,
        report,
    })
}

type PackedCommon = (
    CommonProducts,
    asset_material::UiImagePublication,
    Vec<(asset_core::FamilyId, String, ImageDemandPlan)>,
    Option<ImageDemandPlan>,
);

fn common_pack_key(key: &CommonKey) -> String {
    asset_transport::artifact_cache::cooked_key(
        "common_products_v6",
        &[format!("{key:?}").as_bytes()],
    )
}

fn common_label(label: &str) -> Option<&'static str> {
    match label {
        "seeded common" => Some("seeded common"),
        "supplemental common" => Some("supplemental common"),
        "material donor common" => Some("material donor common"),
        "T5 camouflage" => Some("T5 camouflage"),
        "IW5 camouflage" => Some("IW5 camouflage"),
        _ => None,
    }
}

fn restore_common(key: &str) -> Option<Arc<CommonSet>> {
    let mapped = asset_transport::iwpack::selected_product("common_products", key)?;
    let (mut products, ui_images, donors, mut fpv_plan) =
        bincode::deserialize::<PackedCommon>(&mapped).ok()?;
    products.xanims.restore_cooked_decode_slots();
    products.seed_xanims.restore_cooked_decode_slots();
    products.map_payloads.restore_cooked();
    let mut plan_ids = std::collections::HashMap::new();
    let mut donor_plans = Vec::with_capacity(donors.len());
    for (family, label, mut plan) in donors {
        let label = common_label(&label)?;
        let (old, new) = plan.remint_cooked_id();
        plan_ids.insert(old, new);
        let job = load_jobs::open(JobKind::ImageDecode).namespace(family.as_str());
        if let Some(held) = hold_image_plan(label, Some(plan), job) {
            donor_plans.push((family.as_str(), held));
        }
    }
    if let Some(plan) = &mut fpv_plan {
        let (old, new) = plan.remint_cooked_id();
        plan_ids.insert(old, new);
    }
    let update = |materials: &mut MaterialCatalog| {
        for image in &mut materials.images {
            image.pending_decode = image
                .pending_decode
                .and_then(|old| plan_ids.get(&old).copied());
            image.decoded_by = image.decoded_by.and_then(|old| plan_ids.get(&old).copied());
        }
    };
    update(&mut products.material_seed);
    for donor in Arc::make_mut(&mut products.material_donors) {
        update(&mut donor.materials);
    }
    Some(Arc::new(CommonSet {
        ui_images,
        id: NEXT_COMMON_PROFILE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        products,
        packed_plan_remap: Some(plan_ids),
        donor_started: std::sync::atomic::AtomicBool::new(false),
        donor_plans,
        fpv_plan,
    }))
}

fn record_common(key: &str, common: &CommonSet) {
    if !asset_transport::iwpack::recording() {
        return;
    }
    if common
        .donor_plans
        .iter()
        .any(|(_, held)| common_label(held.label).is_none())
    {
        diag::warn!(Zone, "common products: unknown image plan");
        return;
    }
    let donors: Vec<_> = common
        .donor_plans
        .iter()
        .map(|(family, held)| {
            let family = asset_core::families()
                .iter()
                .find(|candidate| candidate.id().as_str() == *family)
                .expect("common donor family")
                .id();
            (family, held.label, &held.plan)
        })
        .collect();
    let result = asset_transport::cache_put_with("common_products", key, |file| {
        use std::io::Write;
        let mut writer = std::io::BufWriter::with_capacity(1 << 20, file);
        bincode::serialize_into(
            &mut writer,
            &(
                &common.products,
                &common.ui_images,
                donors,
                &common.fpv_plan,
            ),
        )
        .map_err(std::io::Error::other)?;
        writer.flush()
    });
    if let Err(error) = result {
        diag::warn!(Zone, "cooked common products: {error}");
    }
}

async fn prepare_common(key: CommonKey) -> Result<Arc<CommonSet>, String> {
    let started = std::time::Instant::now();
    let pack_key = common_pack_key(&key);
    if asset_transport::iwpack::selected_pack_active() {
        let common = restore_common(&pack_key).ok_or_else(|| {
            format!("selected iwpack is missing or invalid common products for {key}")
        })?;
        diag::info!(
            World,
            "common set: {key} loaded from iwpack in {:.0}ms",
            started.elapsed().as_secs_f32() * 1000.0
        );
        return Ok(common);
    }
    let progress = LoadProgress::default();
    let anchor = key.runtime.clone();
    let profile = key.profile;
    let startup_walk = {
        let anchor = anchor.clone();
        let progress = progress.clone();
        spawn_load(
            async move { walk_startup_material_zones(anchor.as_ref(), &progress, profile).await },
        )
    };
    let seeded_prep = {
        let anchor = anchor.clone();
        let progress = progress.clone();
        let enabled = key.families.clone();
        spawn_load(async move {
            if profile == asset_core::RuntimeProfile::Campaign {
                return SeededCommonPrep::default();
            }
            prepare_seeded_common(anchor.as_deref(), &progress, enabled)
        })
    };
    let supplemental_walk = {
        let anchor = anchor.clone();
        let progress = progress.clone();
        let enabled = key.families.clone();
        spawn_load(async move {
            if profile == asset_core::RuntimeProfile::Campaign {
                return SupplementalCommonProducts::default();
            }
            walk_supplemental_common(anchor.as_deref(), &progress, enabled)
        })
    };
    let runtime_open = {
        let anchor = anchor.clone();
        let progress = progress.clone();
        spawn_load(async move {
            let path = anchor?;
            let stage = progress.begin_scoped(StageId::CommonAssets, "runtime common", None);
            let opened = open_zone_shared(&path);
            finish_zone_open(stage, &opened);
            Some((path, opened))
        })
    };
    let ui_archives = spawn_load(async move {
        let mut ui_images = asset_material::UiImageBuild::default();
        let mut err = None;
        if let Ok(games) = games_root()
            && let Err(error) = ui_images.retain_archives(&games)
        {
            err = Some(format!("UI archives: {error}"));
        }
        (ui_images, err)
    });
    let localize_walk = {
        let anchor = anchor.clone();
        let progress = progress.clone();
        spawn_load(async move {
            let mut report = Vec::new();
            let strings = match anchor {
                Some(path) => {
                    let stage = progress.begin(StageId::Localization, None);
                    let strings =
                        load_localized_strings_beside(&path, &mut report, &stage, profile);
                    stage.done();
                    strings
                }
                None => {
                    progress.record_skipped(StageId::Localization);
                    report.push(
                        "localize: no runtime common_mp — every on-screen string is a gap".into(),
                    );
                    LocalizeCatalog::default()
                }
            };
            (strings, report)
        })
    };
    let campaign_hud_walk = {
        let anchor = anchor.clone();
        spawn_load(async move {
            if profile == asset_core::RuntimeProfile::Campaign {
                anchor.as_deref().map(|path| {
                    let mut catalog = asset_game::MenuCatalog::default();
                    for name in [
                        "code_post_gfx",
                        "localized_code_post_gfx",
                        "common",
                        "localized_common",
                        "patch",
                    ] {
                        let Ok(found) = find_zone_for_tree(path, name) else {
                            continue;
                        };
                        if let Ok(part) = asset_game::load_menu_catalog(&found.path) {
                            catalog.absorb(part);
                        }
                    }
                    crate::CampaignHudCatalog(Arc::new(catalog))
                })
            } else {
                None
            }
        })
    };
    let (
        material_seed,
        mut _common_report,
        runtime_startup_tables,
        startup_light_defs,
        startup_scripts,
        startup_xanims,
    ) = startup_walk.await;
    let SeededCommonProducts {
        materials: mut material_seed,
        sources: seeded_sources,
        tables: mut supplemental_tables,
        images: seed_images,
    } = walk_seeded_common(seeded_prep.await, &progress, material_seed);

    let mut runtime_family = None;
    let mut runtime = crate::CommonCensus::default();
    let mut donor_plans = Vec::new();
    let ordinary_sources;

    if key.foreign.is_none() {
        // No foreign material donor is needed before loading runtime common_mp,
        // so walk runtime common_mp while supplemental donors (e.g. T6) finish in parallel.
        if let Some((path, opened)) = runtime_open.await {
            match opened {
                Ok(image) => match lane(image.game) {
                    Some(selected) => {
                        runtime_family = Some(image.game);
                        runtime = selected.load_common(
                            &path,
                            &image,
                            key.profile,
                            &progress,
                            true,
                            std::mem::take(&mut material_seed),
                        );
                        material_seed = std::mem::take(&mut runtime.material_population);
                    }
                    None => {}
                },
                Err(_) => {}
            }
        }
        let SupplementalCommonProducts {
            sources,
            images,
            report: _,
        } = supplemental_walk.await;
        ordinary_sources = sources;

        donor_plans.extend(images);
    } else {
        let SupplementalCommonProducts {
            mut sources,
            images,
            report: _,
        } = supplemental_walk.await;

        // One common capture supplies both a material seed and weapon products when
        // the requested donor path is already among the supplemental sources.
        if let Some(path) = key.foreign.as_deref() {
            if seeded_sources.iter().any(|source| source.path == path) {
                // This source already captured directly into the shared seed.
            } else if let Some(source) = sources
                .iter_mut()
                .find(|source| source.path.as_deref() == Some(path))
            {
                if let Some(census) = &mut source.census {
                    let materials = std::mem::take(&mut census.material_population);
                    let linked = material_seed.absorb_asset_population(materials);
                    census.scene_models.remap_walk_materials(&linked);
                }
            } else if let Some((family, mut census)) = capture_common_zone(
                path,
                None,
                "material donor common",
                "material donor common",
                &progress,
                &mut _common_report,
            ) {
                material_seed.absorb_asset_population(census.material_population);

                if let Some(plan) = hold_image_plan(
                    "material donor common",
                    census.pending_images.take(),
                    load_jobs::open(JobKind::ImageDecode).namespace(family.as_str()),
                ) {
                    donor_plans.push((family.as_str(), plan));
                }
            }
        }
        ordinary_sources = sources;
        donor_plans.extend(images);
        if let Some((path, opened)) = runtime_open.await {
            match opened {
                Ok(image) => match lane(image.game) {
                    Some(selected) => {
                        runtime_family = Some(image.game);
                        // Common zones have no world assets from which to infer the match profile.
                        runtime = selected.load_common(
                            &path,
                            &image,
                            key.profile,
                            &progress,
                            true,
                            std::mem::take(&mut material_seed),
                        );
                        material_seed = std::mem::take(&mut runtime.material_population);
                    }
                    None => {}
                },
                Err(_) => {}
            }
        }
    }

    let fpv_plan = runtime
        .pending_images
        .take()
        .filter(|plan| !plan.is_empty());
    let mut scripts = runtime.scripts;
    scripts.overlay(startup_scripts);
    let common_film_visions = runtime.film_visions;
    let mut common_light_defs = startup_light_defs;
    common_light_defs.extend(runtime.light_defs);
    let common_pen_table = runtime.pen_table;
    let common_pen_loaded = runtime.pen_table_loaded;
    let common_lochit_table = runtime.lochit_table;
    let common_tracers = runtime.tracers;
    let runtime_teamsets = runtime.teamsets;
    let mut teamsets = std::collections::HashMap::new();
    let mut weapons = runtime.weapons;
    weapons.apply_stats_tables(&runtime_startup_tables.tables);
    let mut fpv_meshes = runtime.fpv;
    let mut world_weapons = runtime.world_weapons;
    let mut projectile_meshes = runtime.projectile_meshes;
    let mut xanims = runtime.xanims;
    xanims.absorb(startup_xanims);
    let mut common_fx = runtime.fx;
    let mut common_fx_models = runtime.fx_models;
    let common_impact = runtime.impact_fx;
    let mut map_payloads = super::map_common_payloads::MapCommonPayloads::default();
    let mut scene_models = Vec::new();
    let mut material_donors = Vec::new();
    let mut source_ui_images = Vec::new();
    if let Some(family) = runtime_family {
        source_ui_images.push((family, runtime.ui_images));
    }
    let mut seed_xanims = XAnimBuild::default();
    let mut seed_fx = FxCatalog::default();
    let mut seed_impact_fx = Vec::new();
    let mut compilers = Vec::new();
    // Publication order belongs to the family, and is independent of the
    // order in which the builder installs families or asynchronous reads finish.
    let mut captures = Vec::new();
    for source in ordinary_sources {
        material_seed.absorb_asset_population(source.startup);
        common_light_defs.extend(source.startup_light_defs);
        supplemental_tables.extend(source.tables);
        if let Some(census) = source.census {
            captures.push((source.family, false, census));
        }
    }
    for source in seeded_sources {
        captures.push((source.family, true, source.census));
    }
    captures.sort_by_key(|(family, _, _)| {
        (
            crate::common_source_family(*family)
                .expect("installed source policy")
                .publication_order,
            *family,
        )
    });
    for (family, seeded, mut census) in captures {
        weapons.absorb(census.weapons);
        fpv_meshes.absorb(census.fpv);
        world_weapons.absorb(census.world_weapons);
        projectile_meshes.absorb(census.projectile_meshes);
        common_fx_models.absorb(census.fx_models);
        common_light_defs.extend(census.light_defs);
        teamsets.extend(census.teamsets);
        map_payloads.insert_surfaces(family, census.shared_surfaces);
        map_payloads.insert_animations(census.player_anim_sources);
        source_ui_images.push((family, census.ui_images));
        compilers.extend(census.preparation);
        seed_impact_fx.extend(census.impact_fx);
        if seeded {
            seed_xanims.absorb(census.xanims);
            seed_fx.absorb(census.fx);
            scene_models.push(census.scene_models);
        } else {
            xanims.absorb(census.xanims);
            common_fx.absorb(census.fx);
            if census.material_population.materials.is_empty() {
                scene_models.push(census.scene_models);
            } else {
                census.material_population.mark_images_common_owned();
                material_donors.push(CommonMaterialDonor {
                    materials: census.material_population,
                    scene: census.scene_models,
                });
            }
        }
    }
    teamsets.extend(runtime_teamsets);
    if let Some(family) = runtime_family {
        map_payloads.insert_surfaces(family, runtime.shared_surfaces);
    }
    let mut runtime_animations = runtime.player_anim_sources;
    runtime_animations.compile();
    map_payloads.insert_animations(runtime_animations);
    scene_models.push(runtime.scene_models);
    for compiler in compilers {
        let prepared = compiler.compile(crate::CommonPreparationProducts {
            weapons,
            materials: material_seed,
            fpv: fpv_meshes,
            world: world_weapons,
            projectiles: projectile_meshes,
            xanims,
            fx: common_fx,
            report: Vec::new(),
        });
        seed_impact_fx.extend(prepared.impact_fx);
        let products = prepared.products;

        (
            weapons,
            material_seed,
            fpv_meshes,
            world_weapons,
            projectile_meshes,
            xanims,
            common_fx,
        ) = (
            products.weapons,
            products.materials,
            products.fpv,
            products.world,
            products.projectiles,
            products.xanims,
            products.fx,
        );
    }
    supplemental_tables.sort_by_key(|source| {
        source.owner().map(|family| {
            (
                crate::common_source_family(family)
                    .expect("installed table owner")
                    .publication_order,
                family,
            )
        })
    });
    let cac_tables: Vec<_> = [
        runtime_startup_tables,
        CommonTables::capture(runtime_family, runtime.cac_tables),
    ]
    .into_iter()
    .chain(supplemental_tables)
    .flat_map(CommonTables::into_owned)
    .collect();
    let mut camouflage_images = Vec::new();
    for (namespace, policy) in asset_game::weapon_policies() {
        if let Some(model) = policy.camouflage.model
            && let Some((_, table)) = cac_tables.iter().find(|(ns, table)| {
                *ns == namespace && table.name.eq_ignore_ascii_case(model.table)
            })
        {
            weapons.prepare_model_camouflages(namespace, table, &material_seed, &fpv_meshes);
        }
        if let Some(material) = policy.camouflage.materials {
            let options = cac_tables
                .iter()
                .find(|(ns, t)| *ns == namespace && t.name.eq_ignore_ascii_case(material.options));
            let choices = cac_tables
                .iter()
                .find(|(ns, t)| *ns == namespace && t.name.eq_ignore_ascii_case(material.choices));
            if let (Some((_, options)), Some((_, choices))) = (options, choices) {
                weapons.prepare_material_camouflages(
                    namespace,
                    options,
                    choices,
                    &mut material_seed,
                    &fpv_meshes,
                    &world_weapons,
                );
                let keys: Vec<_> = (1..=weapons.len() as u32)
                    .flat_map(|id| {
                        weapons
                            .material_camouflages_of(id)
                            .iter()
                            .flat_map(|camo| camo.materials.iter().map(|(_, to)| to.clone()))
                    })
                    .filter(|key| key.namespace == namespace)
                    .collect();
                if let Ok(zone) = games_root().and_then(|root| (material.image_source)(&root)) {
                    let stage = progress.begin_scoped(StageId::Images, material.label, None);
                    let job = load_jobs::open(JobKind::ImageDecode).namespace(namespace.as_str());
                    let plan = asset_material::material_images::plan_material_images_for_keys(
                        &zone.path,
                        &mut material_seed,
                        keys,
                        &stage,
                        load_pool(),
                    );
                    stage.done();
                    if let Some(held) = hold_image_plan(material.label, Some(plan), job) {
                        camouflage_images.push((namespace.as_str(), held));
                    }
                }
            }
        }
    }

    weapons.set_family_tables(cac_tables.clone());
    weapons.prepare_configurations();
    weapons.resolve_fpv_mesh_edges(&fpv_meshes);
    weapons.resolve_world_model_edges(&world_weapons);

    let (strings, _) = localize_walk.await;

    let prepared_ms = started.elapsed().as_secs_f32() * 1000.0;
    diag::info!(
        World,
        "common set: {key} prepared in {prepared_ms:.0}ms; donor images deferred until a match"
    );

    let tail_started = std::time::Instant::now();
    material_seed.mark_images_common_owned();
    let (mut ui_images, _) = ui_archives.await;
    let after_archives_ms = tail_started.elapsed().as_secs_f32() * 1000.0;
    ui_images.retain_materials(&material_seed);
    for donor in &material_donors {
        ui_images.retain_materials(&donor.materials);
    }
    for (family, images) in source_ui_images {
        ui_images.zone_images(family, images);
    }
    let after_retain_ms = tail_started.elapsed().as_secs_f32() * 1000.0;
    let preview_icons = weapons.preview_family_hud_icons();
    let after_editor_ms = tail_started.elapsed().as_secs_f32() * 1000.0;
    for (namespace, family_image, hud_image) in &preview_icons {
        ui_images.preview_fallback(*namespace, family_image, hud_image);
    }
    let campaign_hud = campaign_hud_walk.await;
    let tail_ms = tail_started.elapsed().as_secs_f32() * 1000.0;
    diag::info!(
        World,
        "common set: tail total={tail_ms:.0}ms (archives={after_archives_ms:.0}ms, retain={:.0}ms, editor_weapons={:.0}ms)",
        after_retain_ms - after_archives_ms,
        after_editor_ms - after_retain_ms
    );

    let common = Arc::new(CommonSet {
        ui_images: ui_images.publish(),
        id: NEXT_COMMON_PROFILE_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        products: CommonProducts {
            campaign_hud,
            scripts,
            material_seed,
            map_payloads,
            scene_models,
            light_defs: Arc::new(common_light_defs),
            pen_table: common_pen_table,
            pen_table_loaded: common_pen_loaded,
            lochit_table: common_lochit_table,
            tracers: common_tracers,
            teamsets: Arc::new(teamsets),
            film_visions: Arc::new(common_film_visions),
            weapons,
            fpv_meshes,
            world_weapons,
            projectile_meshes,
            xanims,
            fx: common_fx,
            fx_models: common_fx_models,
            impact_fx: common_impact,
            seed_xanims,
            seed_fx,
            seed_impact_fx: Arc::new(seed_impact_fx),
            material_donors: Arc::new(material_donors),
            strings,
        },
        packed_plan_remap: None,
        donor_started: std::sync::atomic::AtomicBool::new(false),
        donor_plans: seed_images
            .into_iter()
            .chain(camouflage_images)
            .chain(donor_plans)
            .collect(),
        fpv_plan,
    });
    record_common(&pack_key, &common);
    Ok(common)
}
