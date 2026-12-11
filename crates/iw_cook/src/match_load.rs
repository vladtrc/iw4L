use std::path::PathBuf;

use frame::{LaunchIdentity, MapLoadApproved, MapLoadFailed};

use crate::merged_map::MergedMap;
use asset_transport::progress::LoadProgress;

pub struct MatchLoadRequest {
    pub pack: asset_transport::iwpack::PackSelection,
    pub match_key: frame::MatchKey,
    pub profile: Option<asset_core::RuntimeProfile>,

    pub zone: String,
    pub zone_ff: Result<PathBuf, String>,
    pub common_mp: Result<PathBuf, String>,
    pub progress: LoadProgress,
    pub families: frame::AssetFamilies,
    /// The merged map `zone` is world 0 of, if the request named one.
    pub merged: Option<MergedMap>,
}

/// Owned admission input. Resolving a map may involve a CPU cooker process or
/// filesystem discovery; neither belongs on the frame schedule.
pub struct PendingMapResolution {
    pub approved: MapLoadApproved,
    pub progress: LoadProgress,
    pub identity: LaunchIdentity,
    pub role: frame::RuntimeRole,
    pub dvars: frame::UiMenuDvars,
    pub server_families: Option<frame::AssetFamilies>,
}

impl PendingMapResolution {
    pub fn resolve(self) -> Result<MatchLoadRequest, MapLoadFailed> {
        resolve_map_load(
            &self.approved,
            &self.identity,
            self.role,
            &self.dvars,
            self.server_families.as_ref(),
            self.progress,
        )
    }
}

#[derive(Clone, Debug)]
pub struct MatchLoadAccepted {
    pub match_key: frame::MatchKey,
    pub zone: String,
    pub families: frame::AssetFamilies,
}

/// Single owner of the request lifecycle. The last process remains readable
/// after completion; only the pending request and accepted walk are transient.
#[derive(Default)]
pub struct LoadRuntime {
    pub unresolved: Option<PendingMapResolution>,
    pub request: Option<MatchLoadRequest>,
    pub accepted: Option<MatchLoadAccepted>,
    pub process: Option<crate::MapLoadProcess>,
    busy: bool,
}

impl LoadRuntime {
    pub fn with_request(request: MatchLoadRequest) -> Self {
        Self {
            request: Some(request),
            ..Self::default()
        }
    }

    /// Preserve one process from resolution through preparation and admission.
    pub fn ensure_process(
        &mut self,
        match_key: frame::MatchKey,
        zone: &str,
        progress: &LoadProgress,
    ) {
        if self
            .process
            .as_ref()
            .is_some_and(|process| process.progress.same_request(progress))
        {
            return;
        }
        self.process = Some(crate::MapLoadProcess::new(
            match_key,
            zone,
            progress.clone(),
        ));
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn queue_resolution(&mut self, pending: PendingMapResolution) {
        if let Some(process) = &mut self.process
            && !process.progress.same_request(&pending.progress)
        {
            process.cancel();
        }
        if let Some(previous) = self.unresolved.replace(pending) {
            previous.progress.cancel();
        }
        if let Some(request) = self.request.take() {
            request.progress.cancel();
        }
    }

    pub fn mark_resolving(&mut self) {
        self.busy = true;
    }

    pub fn has_pending_request(&self) -> bool {
        self.unresolved.is_some() || self.request.is_some()
    }

    pub fn mark_started(&mut self) {
        self.request = None;
        self.busy = true;
    }

    pub fn finish_walk(&mut self) {
        self.busy = false;
    }

    pub fn clear_walk(&mut self) {
        self.busy = false;
        self.accepted = None;
    }

    pub fn cancel_pending(&mut self) {
        if let Some(pending) = self.unresolved.take() {
            pending.progress.cancel();
        }
        if let Some(request) = self.request.take() {
            request.progress.cancel();
        }
        self.clear_walk();
    }

    pub fn pending(&self) -> bool {
        self.busy || self.has_pending_request() || self.accepted.is_some()
    }
}

pub struct PreparedSoundBank {
    pub catalog: std::sync::Arc<asset_audio::SoundCatalog>,
    pub iwd: std::sync::Arc<asset_transport::NamespaceSoundIwd>,
    pub gaps: usize,
}

pub struct PreparedMatchSound {
    pub namespace: asset_core::FamilyId,
    pub match_key: frame::MatchKey,
    pub common_profile_id: u64,
    pub sound: Result<PreparedSoundBank, String>,
}

/// Resolve an approved request into owned loader input. Publication and
/// scheduling belong to the application, not the asset loader.
fn resolve_map_load(
    request: &MapLoadApproved,
    identity: &LaunchIdentity,
    role: frame::RuntimeRole,
    dvars: &frame::UiMenuDvars,
    server_families: Option<&frame::AssetFamilies>,
    progress: LoadProgress,
) -> Result<MatchLoadRequest, MapLoadFailed> {
    let fail = |error| MapLoadFailed {
        match_key: request.match_key,
        zone: request.zone.clone(),
        error,
    };
    if progress.is_canceled() {
        return Err(fail("map admission canceled".into()));
    }
    let merged = MergedMap::find(&identity.artifacts, &request.zone)
        .transpose()
        .map_err(fail)?;
    let server_selection = if role == frame::RuntimeRole::Client || !request.match_key.is_none() {
        Some(
            server_families
                .cloned()
                .ok_or_else(|| fail("Server asset families were not supplied".to_owned()))?,
        )
    } else {
        None
    };
    let cook_families = match server_selection.as_ref() {
        Some(families) => crate::pack::CookFamilies::Exact(families.clone()),
        None => crate::pack::CookFamilies::from_dvars(dvars).map_err(fail)?,
    };
    if merged.is_none()
        && (server_selection.is_some() || role.runs_authority())
        && request.profile != Some(asset_core::RuntimeProfile::Campaign)
    {
        crate::pack::ensure_session_pack(
            &request.zone,
            &identity.artifacts,
            &cook_families,
            &progress,
        )
        .map_err(fail)?;
    }
    if progress.is_canceled() {
        return Err(fail("map admission canceled".into()));
    }
    let pack = crate::pack::selection_for_variant(&request.zone, &cook_families).map_err(fail)?;
    pack.scope(|| {
        let games = asset_transport::GamesRoot(identity.games_root.clone());
        let trees = asset_transport::NamespaceTrees::discover(&games);
        let have =
            frame::AssetFamilies::from_families(trees.present().map(|(ns, _)| ns.as_str())).0;
        let selection = match server_selection {
            Some(families) => Ok(families),
            None => frame::AssetFamilies::from_inventory(&have, dvars),
        };
        let families = selection
            .and_then(|families| {
                match &merged {
                    Some(merged) => merged
                        .scene()
                        .worlds
                        .iter()
                        .try_for_each(|zone| families.require_map(zone))?,
                    None => families.require_map(&request.zone)?,
                }
                if let Some(message) = families.missing_notice(&have) {
                    return Err(message);
                }
                Ok(families)
            })
            .map_err(fail)?;
        let map_zone = merged
            .as_ref()
            .map_or(request.zone.as_str(), MergedMap::zone);
        let found =
            asset_transport::find_zone_file(&games, map_zone).map_err(|error| MapLoadFailed {
                match_key: request.match_key,
                zone: map_zone.to_owned(),
                error,
            })?;
        let common_mp =
            asset_transport::find_runtime_common_mp(&games, &found.path).map(|zone| zone.path);
        // Each request owns its progress; previous tasks cannot publish into it.
        Ok(MatchLoadRequest {
            pack: pack.clone(),
            match_key: request.match_key,
            profile: request.profile,
            zone: found.zone_name,
            zone_ff: Ok(found.path),
            common_mp,
            progress,
            families,
            merged,
        })
    })
}
