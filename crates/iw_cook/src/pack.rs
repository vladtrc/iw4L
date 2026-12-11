//! Map pack admission. The host stages a target pack for discovery, then
//! activates it only after the previous load has retired.
use crate::material_programs::ports_variant;
use asset_transport::iwpack::{self, PackSelection};
use asset_transport::{LoadProgress, StageId};
use std::path::{Path, PathBuf};

fn valid_zone(zone: &str) -> bool {
    !zone.is_empty()
        && zone
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b':'))
}

fn auto_disabled() -> bool {
    iwpack::recording() || std::env::var_os("IW4L_PACK_DISABLE_AUTO").is_some()
}

/// A canonical, process-independent description of the family policy.
#[derive(Clone, Debug, Default)]
pub enum CookFamilies {
    #[default]
    Default,
    Exact(frame::AssetFamilies),
    Overrides(std::collections::BTreeMap<String, bool>),
}

impl CookFamilies {
    pub fn from_environment() -> Result<Self, String> {
        Self::from_dvars(&frame::UiMenuDvars::default())
    }

    pub fn from_dvars(dvars: &frame::UiMenuDvars) -> Result<Self, String> {
        let mut overrides = std::collections::BTreeMap::new();
        for (family, setting) in frame::AssetFamilies::settings() {
            let env = std::env::var(format!(
                "IW4L_ASSETS_{}",
                family.as_str().to_ascii_uppercase()
            ))
            .ok();
            if let Some(value) = dvars.get(&setting).or(env.as_deref()) {
                let enabled = match value {
                    "0" => false,
                    "1" => true,
                    _ => return Err(format!("{setting} must be 0 or 1")),
                };
                overrides.insert(family.as_str().to_owned(), enabled);
            }
        }
        Ok(if overrides.is_empty() {
            Self::Default
        } else {
            Self::Overrides(overrides)
        })
    }

    pub fn parse_exact(value: &str) -> Result<Self, String> {
        let tokens = value
            .split(',')
            .filter(|value| !value.is_empty())
            .collect::<Vec<_>>();
        if tokens
            .iter()
            .any(|token| asset_transport::FamilyId::parse(token).is_none())
        {
            return Err("unknown family in cooker request".into());
        }
        Ok(Self::Exact(frame::AssetFamilies::from_families(tokens)))
    }

    pub fn parse_overrides(value: &str) -> Result<Self, String> {
        let mut overrides = std::collections::BTreeMap::new();
        for pair in value.split(',') {
            let (token, enabled) = pair
                .split_once('=')
                .ok_or("invalid cooker family override")?;
            let family = asset_transport::FamilyId::parse(token)
                .ok_or("unknown family in cooker request")?;
            if family == asset_transport::FamilyId::IW4 {
                return Err("primary family cannot be overridden".into());
            }
            let enabled = match enabled {
                "0" => false,
                "1" => true,
                _ => return Err("invalid family override value".into()),
            };
            if overrides.insert(token.to_owned(), enabled).is_some() {
                return Err("duplicate family override".into());
            }
        }
        Ok(Self::Overrides(overrides))
    }

    pub fn cli_argument(&self) -> Option<(&'static str, String)> {
        match self {
            Self::Default => None,
            Self::Exact(families) => Some((
                "--families",
                families.0.iter().collect::<Vec<_>>().join(","),
            )),
            Self::Overrides(rows) => Some((
                "--family-overrides",
                rows.iter()
                    .map(|(token, enabled)| format!("{token}={}", u8::from(*enabled)))
                    .collect::<Vec<_>>()
                    .join(","),
            )),
        }
    }

    fn suffix(&self) -> String {
        match self.cli_argument() {
            None => String::new(),
            Some((flag, value)) => {
                let domain = if flag == "--families" {
                    "pack_families_v1"
                } else {
                    "pack_family_overrides_v1"
                };
                format!(
                    "-{}",
                    asset_transport::artifact_cache::cooked_key(domain, &[value.as_bytes()])
                )
            }
        }
    }

    fn resolve(&self, have: &frame::AssetFamilies) -> Result<frame::AssetFamilies, String> {
        match self {
            Self::Exact(families) => {
                if let Some(error) = families.missing_notice(&have.0) {
                    return Err(error);
                }
                Ok(families.clone())
            }
            Self::Default => {
                frame::AssetFamilies::from_inventory(&have.0, &frame::UiMenuDvars::default())
            }
            Self::Overrides(rows) => {
                let mut dvars = frame::UiMenuDvars::default();
                for (token, enabled) in rows {
                    dvars.set(
                        &format!("sv_assets_{token}"),
                        if *enabled { "1" } else { "0" },
                    );
                }
                frame::AssetFamilies::from_inventory(&have.0, &dvars)
            }
        }
    }
}

pub(crate) const PACK_IDENTITY_KIND: &str = "pack_identity";
const PACK_IDENTITY_KEY: &str = "v1";

fn pack_identity(zone: &str, families: &CookFamilies) -> Vec<u8> {
    let zone = zone.to_ascii_lowercase();
    let zone = zone.strip_prefix("iw4:").unwrap_or(&zone);
    let (flag, value) = families.cli_argument().unwrap_or(("", String::new()));
    format!("IWPID001\n{zone}\n{flag}\n{value}").into_bytes()
}

fn verify_pack_identity(
    selection: &PackSelection,
    zone: &str,
    families: &CookFamilies,
) -> Result<(), String> {
    if selection.path().is_none() || zone.is_empty() {
        return Ok(());
    }
    selection.scope(|| {
        if !iwpack::selected_contains(PACK_IDENTITY_KIND, PACK_IDENTITY_KEY) {
            return Err(
                "selected pack lacks its map/family-policy identity; recook required".into(),
            );
        }
        let bytes = iwpack::selected_product(PACK_IDENTITY_KIND, PACK_IDENTITY_KEY)
            .ok_or("invalid cooked pack identity")?;
        if &bytes[..] != pack_identity(zone, families) {
            return Err(format!(
                "selected pack identity differs from requested map/family policy: {zone}"
            ));
        }
        Ok(())
    })
}

fn automatic_candidates(zone: &str, artifacts: &Path, families: &CookFamilies) -> Vec<PathBuf> {
    if !valid_zone(zone) {
        return Vec::new();
    }
    let zone = zone.to_ascii_lowercase();
    let directory = std::env::var_os("IW4L_PACK_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| artifacts.join("packs"));
    let suffix = families.suffix();
    let mut candidates = vec![directory.join(format!("{}{suffix}.iwpack", zone.replace(':', "-")))];
    if let Some(bare) = zone.strip_prefix("iw4:") {
        candidates.push(directory.join(format!("{bare}{suffix}.iwpack")));
    }
    candidates
}

fn versioned_path(path: &Path) -> PathBuf {
    path.with_extension(format!("{}.iwpack", ports_variant()))
}

// A previous cook may already own the conventional immutable name.
// Prefer the current variant for either spelling of an IW4 map.
fn existing_candidate(candidates: &[PathBuf]) -> Option<PathBuf> {
    candidates
        .iter()
        .map(|path| versioned_path(path))
        .chain(candidates.iter().cloned())
        .find(|path| path.is_file())
}

fn has_current_ports(path: &Path) -> Result<bool, String> {
    let selection = PackSelection::open(path.to_owned())?;
    selection.scope(|| {
        let variant = ports_variant();
        if !iwpack::selected_contains(PACK_IDENTITY_KIND, &variant) {
            return Ok(false);
        }
        let bytes = iwpack::selected_product(PACK_IDENTITY_KIND, &variant)
            .ok_or("invalid compiled ports identity")?;
        let key = std::str::from_utf8(&bytes).map_err(|_| "invalid compiled ports key")?;
        Ok(iwpack::selected_contains("compiled_ports", key))
    })
}

pub(crate) fn selection_for_variant(
    zone: &str,
    families: &CookFamilies,
) -> Result<PackSelection, String> {
    let selected = if let Some(path) = std::env::var_os("IW4L_PACK") {
        PackSelection::open(PathBuf::from(path))?
    } else if auto_disabled() || !valid_zone(zone) {
        PackSelection::default()
    } else {
        let artifacts = asset_transport::ensure_artifacts_dir()?;
        existing_candidate(&automatic_candidates(zone, &artifacts, families))
            .map(PackSelection::open)
            .transpose()?
            .unwrap_or_default()
    };
    selected
        .validate()
        .map_err(|error| format!("{error} for map {zone}"))?;
    verify_pack_identity(&selected, zone, families)?;
    if !zone.is_empty() && selected.path().is_none() {
        diag::info!(Zone, "iwpack: no selected pack for {zone}; source mode");
    }
    Ok(selected)
}

/// Process-specific CPU cooker service installed by the application host.
/// Libraries and headless tools need not know how to launch that process.
pub type PackBuilder = fn(&str, &Path, &CookFamilies, &LoadProgress) -> Result<(), String>;
static PACK_BUILDER: std::sync::OnceLock<PackBuilder> = std::sync::OnceLock::new();

pub fn install_pack_builder(builder: PackBuilder) -> Result<(), String> {
    PACK_BUILDER
        .set(builder)
        .map_err(|_| "pack builder already installed".into())
}

fn ensure_automatic_pack(
    zone: &str,
    artifacts: &Path,
    families: &CookFamilies,
    build: impl FnOnce(&str, &Path) -> Result<(), String>,
) -> Result<(), String> {
    if std::env::var_os("IW4L_PACK").is_none()
        && !auto_disabled()
        && !iwpack::strict_requested()
        && valid_zone(zone)
        && asset_transport::split_zone_key(zone)
            .1
            .to_ascii_lowercase()
            .starts_with("mp_")
        && (matches!(families, CookFamilies::Exact(_))
            || std::env::var_os("IW4L_MASTER_JOIN").is_none())
        && crate::MergedMap::find(artifacts, zone).is_none()
    {
        let candidates = automatic_candidates(zone, artifacts, families);
        let target = match existing_candidate(&candidates) {
            Some(path) if has_current_ports(&path)? => return Ok(()),
            Some(path) if candidates.contains(&path) => versioned_path(&path),
            Some(path) => return Err(format!("invalid compiled ports in {}", path.display())),
            None => candidates[0].clone(),
        };
        diag::info!(Zone, "iwpack: preparing {}", target.display());
        let result = build(zone, &target);
        // Another cooker may have won the exclusive publication race.
        // Only a valid selected pack is allowed to replace this result.
        if !target.is_file() {
            result?;
            return Err(format!("cooker did not publish {}", target.display()));
        }
    }
    Ok(())
}

/// Resolve a missing or outdated ordinary local-session pack on the load worker. The
/// child cook owns its source state; selection is still published by the
/// main load schedule only after all prior workers retire.
pub(crate) fn ensure_session_pack(
    zone: &str,
    artifacts: &Path,
    families: &CookFamilies,
    progress: &LoadProgress,
) -> Result<(), String> {
    let Some(builder) = PACK_BUILDER.get() else {
        return Ok(());
    };
    ensure_automatic_pack(zone, artifacts, families, |zone, target| {
        if progress.is_canceled() {
            return Err("pack preparation canceled".into());
        }
        let stage = progress.begin_scoped(StageId::MapAssets, "offline pack preparation", None);
        let result = builder(zone, target, families, progress);
        if progress.is_canceled() {
            stage.cancel();
        } else if result.is_ok() {
            stage.done();
        } else {
            stage.fail();
        }
        result
    })
}

/// Startup selection uses the same candidate and publication policy.
pub fn configure_map_pack(
    zone: &str,
    artifacts: &Path,
    build: impl FnOnce(&str, &Path, &CookFamilies) -> Result<(), String>,
) -> Result<(), String> {
    let families = CookFamilies::from_environment()?;
    ensure_automatic_pack(zone, artifacts, &families, |zone, target| {
        build(zone, target, &families)
    })?;
    let selection = selection_for_variant(zone, &families)?;
    if !iwpack::try_activate(&selection) {
        return Err("cannot configure iwpack while asset loads are active".into());
    }
    Ok(())
}

/// Automatic packs do not own the frontend shell. A source-mode shell can
/// prepare after old loads retire.
pub fn try_activate_shell() -> bool {
    // Shell CAC is a native-only source walk until it has its own cooked
    // product. Never run it under a pinned/strict map pack.
    if std::env::var_os("IW4L_PACK").is_some() || iwpack::strict_requested() {
        return false;
    }
    iwpack::try_activate(&PackSelection::default())
}

/// Prepare a plain map through the same CPU asset admission path used by
/// runtime loading, without initializing a window, renderer, mixer or network.
pub async fn cook_map_products(
    zone: &str,
    target: PathBuf,
    configured_roots: Vec<PathBuf>,
    requested_families: CookFamilies,
) -> Result<usize, String> {
    if !valid_zone(zone) {
        return Err("invalid map name".into());
    }
    let transaction = iwpack::RecordingTransaction::begin(target)?;
    asset_transport::cache_put(
        PACK_IDENTITY_KIND,
        PACK_IDENTITY_KEY,
        &pack_identity(zone, &requested_families),
    )?;
    asset_transport::set_game_folders(configured_roots);
    prepare_map_products(zone, requested_families).await?;
    transaction.commit()
}

async fn prepare_map_products(zone: &str, requested_families: CookFamilies) -> Result<(), String> {
    let games = asset_transport::games_root()?;
    // The direct-map runtime has a startup/menu discovery consumer. Capture
    // its complete inventory during the offline transaction, not on entry.
    let _ = asset_transport::list_mp_map_packs(&games);
    let _ = asset_transport::video_dirs(&games.0);
    let found = asset_transport::find_zone_file(&games, zone)?;
    let common = asset_transport::find_runtime_common_mp(&games, &found.path)?.path;
    let trees = asset_transport::NamespaceTrees::discover(&games);
    let have =
        frame::AssetFamilies::from_families(trees.present().map(|(family, _)| family.as_str()));
    let families = requested_families.resolve(&have)?;
    families.require_map(zone)?;
    if let Some(family) = asset_transport::zone_game_for_path(&found.path) {
        families.require_map(&format!("{}:{}", family.as_str(), found.zone_name))?;
    }

    // The plain-map launcher requires this separate frontend catalog before
    // admitting the prepared map. Record it using its ordinary CPU reader.
    let (_, report) = asset_game::load_ui_menu_catalog(&games);
    for line in report {
        diag::info!(Zone, "{line}");
    }
    let preview_path = found.path.clone();
    let name = found.zone_name;
    let outcome = crate::session_load::load_prepared_match_with_atlas(
        Ok(found.path),
        Ok(common),
        asset_transport::LoadProgress::new(),
        families,
        Default::default(),
        None,
        Some(games),
        &name,
    )
    .await;
    let prepared = match outcome {
        crate::MatchLoadOutcome::Ready(prepared) => prepared,
        crate::MatchLoadOutcome::Canceled => return Err("map preparation canceled".into()),
        crate::MatchLoadOutcome::Refused(error) => return Err(error),
    };
    // This is a source-backed CPU product, not a rendered screenshot.
    asset_material::decode_map_preview(&prepared.ui_images, &preview_path, &name)?;
    drop(prepared);
    Ok(())
}
