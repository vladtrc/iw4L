use std::path::PathBuf;

use runtime_contracts::{LaunchIdentity, MapLoadApproved, MapLoadFailed};

use crate::merged_map::MergedMap;
use asset_transport::progress::LoadProgress;

pub struct MatchLoadRequest {
    pub match_key: runtime_contracts::MatchKey,
    pub profile: Option<asset_core::RuntimeProfile>,

    pub zone: String,
    pub zone_ff: Result<PathBuf, String>,
    pub common_mp: Result<PathBuf, String>,
    pub progress: LoadProgress,
    pub families: runtime_contracts::AssetFamilies,
    /// The merged map `zone` is world 0 of, if the request named one.
    pub merged: Option<MergedMap>,
}

#[derive(Clone, Debug)]
pub struct MatchLoadAccepted {
    pub match_key: runtime_contracts::MatchKey,
    pub zone: String,
    pub families: runtime_contracts::AssetFamilies,
}

/// Single owner of the request lifecycle. The last process remains readable
/// after completion; only the pending request and accepted walk are transient.
#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default)]
pub struct LoadRuntime {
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

    pub fn busy(&self) -> bool {
        self.busy
    }

    pub fn mark_started(&mut self) {
        self.request = None;
        self.busy = true;
    }

    pub fn clear_walk(&mut self) {
        self.busy = false;
        self.accepted = None;
    }

    pub fn cancel_pending(&mut self) {
        if let Some(request) = self.request.take() {
            request.progress.cancel();
        }
        self.clear_walk();
    }

    pub fn pending(&self) -> bool {
        self.busy || self.request.is_some() || self.accepted.is_some()
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
pub struct PreparedMatchSound {
    pub namespace: asset_core::FamilyId,
    pub match_key: runtime_contracts::MatchKey,
    pub zone: String,
    pub common_profile_id: u64,
    pub sound: Result<asset_audio::SoundCatalog, String>,
    pub gaps: usize,
}

/// Resolve an approved request into owned loader input. Publication and
/// scheduling belong to the application, not the asset loader.
pub fn resolve_map_load(
    request: &MapLoadApproved,
    identity: &LaunchIdentity,
    role: runtime_contracts::RuntimeRole,
    dvars: &runtime_contracts::UiMenuDvars,
    server_families: Option<&runtime_contracts::AssetFamilies>,
) -> Result<MatchLoadRequest, MapLoadFailed> {
    let fail = |error| MapLoadFailed {
        match_key: request.match_key,
        zone: request.zone.clone(),
        error,
    };
    let merged = MergedMap::find(&identity.artifacts, &request.zone)
        .transpose()
        .map_err(fail)?;
    let server_selection =
        if role == runtime_contracts::RuntimeRole::Client || !request.match_key.is_none() {
            Some(
                server_families
                    .cloned()
                    .ok_or_else(|| fail("Server asset families were not supplied".to_owned()))?,
            )
        } else {
            None
        };
    let games = asset_transport::GamesRoot(identity.games_root.clone());
    let trees = asset_transport::NamespaceTrees::discover(&games);
    let have =
        runtime_contracts::AssetFamilies::from_families(trees.present().map(|(ns, _)| ns.as_str()))
            .0;
    let selection = match server_selection {
        Some(families) => Ok(families),
        None => runtime_contracts::AssetFamilies::from_inventory(&have, dvars),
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
        match_key: request.match_key,
        profile: request.profile,
        zone: found.zone_name,
        zone_ff: Ok(found.path),
        common_mp,
        progress: LoadProgress::new(),
        families,
        merged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_keeps_process_after_walk_ends() {
        let progress = LoadProgress::new();
        let mut runtime = LoadRuntime::with_request(MatchLoadRequest {
            match_key: runtime_contracts::MatchKey::default(),
            profile: None,
            zone: "synthetic".into(),
            zone_ff: Err("synthetic".into()),
            common_mp: Err("synthetic".into()),
            progress: progress.clone(),
            families: runtime_contracts::AssetFamilies::from_families(["iw4"]),
            merged: None,
        });
        assert!(runtime.pending());
        runtime.process = Some(crate::MapLoadProcess::new(
            runtime_contracts::MatchKey::default(),
            "synthetic",
            progress.clone(),
        ));
        runtime.mark_started();
        assert!(runtime.busy());
        assert!(runtime.request.is_none());
        runtime.clear_walk();
        assert!(!runtime.pending());
        assert!(runtime.process.is_some());
        assert!(!progress.is_canceled());
    }

    #[test]
    fn missing_family_selection_retains_request_identity() {
        let root =
            std::env::temp_dir().join(format!("iw4l-unused-loader-root-{}", std::process::id()));
        let identity = LaunchIdentity {
            role_label: "synthetic".to_owned(),
            games_root: root.clone(),
            artifacts: root,
            zone: String::new(),
        };
        let request = MapLoadApproved {
            match_key: runtime_contracts::MatchKey::default(),
            zone: "synthetic-loader-probe".to_owned(),
            profile: None,
        };
        let Err(error) = resolve_map_load(
            &request,
            &identity,
            runtime_contracts::RuntimeRole::Client,
            &runtime_contracts::UiMenuDvars::default(),
            None,
        ) else {
            panic!("missing selection must be refused");
        };
        assert_eq!(error.match_key, request.match_key);
        assert_eq!(error.zone, request.zone);
        assert_eq!(error.error, "Server asset families were not supplied");
    }
}
