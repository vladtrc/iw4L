//! The single background session load: asset products, atlas preparation and
//! sound composition complete before publication to the main schedule.
use asset_transport::progress::LoadProgress;
use assets::session_load::{
    MatchLoadOutcome, PreparedMatch, atlas_load, load_prepared_match_with_atlas,
};
use assets::{MapLoadProcess, MatchLoadAccepted, PreparedMatchSound};
use async_task::Task;
use frame::{FrameState, MapLoadFailed};
use futures_lite::future;

pub(crate) fn approve_map_load(frame: &mut FrameState, session: &mut crate::SessionState) {
    let Some(identity) = frame.launch_identity.as_ref().map(|v| v.get()) else {
        return;
    };
    let approved: Vec<_> = frame
        .map_load_approved
        .read(&mut session.map_load_approved_cursor)
        .cloned()
        .collect();
    let role = frame.role;
    let dvars = &frame.ui_menu_dvars;
    let server_families = frame.asset_families.as_ref();
    let mut failures = Vec::new();
    for request in &approved {
        match assets::resolve_map_load(request, identity, role, dvars, server_families) {
            Ok(candidate) => {
                session.load_runtime.request = Some(candidate);
            }
            Err(error) => {
                failures.push(error);
            }
        }
    }
    for failed in failures {
        frame.map_load_failed.push(failed);
    }
}

fn loading(frame: &FrameState) -> bool {
    frame.lifecycle.scope == frame::MatchScope::Loading
}

struct MatchLoadTask {
    task: Task<Result<Option<PreparedMatchReady>, MapLoadFailed>>,
    match_key: frame::MatchKey,
    zone: String,
    progress: LoadProgress,
}

pub(crate) struct PreparedMatchReady {
    pub match_key: frame::MatchKey,
    pub zone: String,
    pub prepared: Option<PreparedMatch>,
    pub atlas: Option<crate::atlas::PreparedAtlas>,
}

#[derive(Default)]
pub struct LoadTaskRuntime {
    task: Option<MatchLoadTask>,
}

impl LoadTaskRuntime {
    pub fn start(&mut self, frame: &mut FrameState, session: &mut crate::SessionState) {
        if self.task.is_some()
            || frame.lifecycle.scope != frame::MatchScope::Loading
            || frame.retiring.busy()
        {
            return;
        }
        let Some(request) = session.load_runtime.request.as_ref() else {
            return;
        };
        if let Some(error) = request.zone_ff.as_ref().err() {
            let failed = frame::MapLoadFailed {
                match_key: request.match_key,
                zone: request.zone.clone(),
                error: error.clone(),
            };
            session.load_runtime.request = None;
            session.load_runtime.clear_walk();
            frame.map_load_failed.push(failed);
            return;
        }
        // Discovery validated this pack without changing the old world's
        // selection. Wait for all old loader leases before starting map/audio.
        if !asset_transport::iwpack::try_activate(&request.pack) {
            return;
        }
        let profile = request.profile;
        let zone_ff = request.zone_ff.clone();
        let common_mp = request.common_mp.clone();
        let progress = request.progress.clone();

        let match_key = request.match_key;
        let zone = request.zone.clone();
        let zone_accepted = zone.clone();
        let zone_task = zone.clone();
        let cancel_handle = progress.clone();
        let process = MapLoadProcess::new(match_key, zone.clone(), cancel_handle.clone());
        let families = request.families.clone();
        let accepted_families = families.clone();
        let games = frame
            .launch_identity
            .as_ref()
            .map(|identity| asset_transport::GamesRoot(identity.games_root.clone()));
        let atlas = atlas_load(games.as_ref(), request.merged.as_ref());
        let merged = request.merged.clone();
        session.merged_map = merged.clone();
        let task = assets::spawn_load(async move {
            let sound_path = zone_ff.clone();
            let expected_profile = profile.unwrap_or_else(|| {
                if zone.starts_with("mp_") || zone.contains(":mp_") {
                    asset_core::RuntimeProfile::Multiplayer
                } else {
                    asset_core::RuntimeProfile::Campaign
                }
            });
            let sound_task = match (&games, &sound_path) {
                (Some(games), Ok(path)) => {
                    let (games, path, families) = (games.clone(), path.clone(), families.clone());
                    Some(assets::spawn_load(async move {
                        asset_audio::gather_sound_sources_for_profile(
                            &games,
                            &path,
                            expected_profile,
                            |ns| families.enabled(ns.as_str()),
                        )
                    }))
                }
                _ => None,
            };
            match load_prepared_match_with_atlas(
                    zone_ff,
                    common_mp,
                    progress.clone(),
                    families.clone(),
                    atlas,
                    profile,
                )
            .await
            {
                MatchLoadOutcome::Ready(mut prepared) => {
                    if progress.is_canceled() {
                        return Ok(None);
                    }
                    let atlas = crate::atlas::prepare_atlas(
                        merged.as_ref(),
                        std::mem::take(&mut prepared.atlas_worlds),
                        &mut prepared.clip,
                        &progress,
                    );
                    if progress.is_canceled() {
                        return Ok(None);
                    }
                    let atlas = atlas.map_err(|error| frame::MapLoadFailed {
                        match_key,
                        zone: zone.clone(),
                        error,
                    })?;
                    prepared.sound = Some(match (games, sound_path) {
                        (Some(games), Ok(path)) => {
                            let sources = if prepared.profile == expected_profile {
                                sound_task.expect("sound gather task").await
                            } else {
                                drop(sound_task);
                                asset_audio::gather_sound_sources_for_profile(
                                    &games,
                                    &path,
                                    prepared.profile,
                                    |ns| families.enabled(ns.as_str()),
                                )
                            };
                            let map = prepared
                                .sound
                                .take()
                                .unwrap_or_else(|| Err("the map zone never opened".into()));
                            let bank = asset_audio::compose_sound_bank(
                                sources,
                                &zone,
                                prepared
                                    .prepared_map
                                    .namespace
                                    .expect("prepared map family"),
                                map,
                            ).map_err(|error| frame::MapLoadFailed {
                                match_key, zone: zone.clone(), error,
                            })?;
                            if asset_transport::iwpack::recording() {
                                let mut trees = asset_transport::NamespaceTrees::discover(&games);
                                trees.adopt_zone(&path);
                                trees.retain(|ns| families.enabled(ns.as_str()));
                                let (iwd, lines) = asset_transport::NamespaceSoundIwd::open(&trees);
                                for line in lines {
                                    diag::info!(Audio, "{line}");
                                }
                                let stage = progress.begin_scoped(asset_transport::StageId::Audio, "cook streams", None);
                                if let Err(error) = audio::cook_map_streams(&bank.catalog, &iwd, &stage) {
                                    stage.fail();
                                    return Err(frame::MapLoadFailed {
                                        match_key, zone: zone.clone(), error,
                                    });
                                }
                                stage.done();
                            }
                            prepared.sound_gaps = bank.gaps.len();
                            prepared.script_sound_aliases =
                                Some(bank.catalog.script_alias_looping());
                            prepared.script_sound_channels = bank
                                .catalog
                                .channels_in(asset_core::FamilyId::IW4)
                                .map(|channels| {
                                    channels
                                        .iter()
                                        .map(|channel| channel.name.clone())
                                        .collect()
                                });
                            Ok(bank.catalog)
                        }
                        _ => Err("no launch identity or map path to compose the sound bank".into()),
                    });
                    if progress.is_canceled() {
                        return Ok(None);
                    }
                    Ok(Some(PreparedMatchReady {
                        match_key,
                        zone,
                        prepared: Some(*prepared),
                        atlas,
                    }))
                }
                MatchLoadOutcome::Canceled => Ok(None),
                MatchLoadOutcome::Refused(error) => Err(frame::MapLoadFailed {
                    match_key,
                    zone,
                    error,
                }),
            }
        });
        session.load_runtime.mark_started();
        session.load_runtime.process = Some(process);
        session.load_runtime.accepted = Some(MatchLoadAccepted {
            match_key,
            zone: zone_accepted,
            families: accepted_families,
        });
        self.task = Some(MatchLoadTask {
            task,
            match_key,
            zone: zone_task,
            progress: cancel_handle,
        });
    }

    pub fn poll(&mut self, frame: &mut FrameState, session: &mut crate::SessionState) {
        if self.task.is_none() {
            return;
        }
        if !loading(frame) {
            self.cancel(frame);
            return;
        }
        let task = self.task.as_mut().expect("load task");

        let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            future::block_on(future::poll_once(&mut task.task))
        }));
        let outcome = match polled {
            Ok(None) => return,
            Ok(Some(outcome)) => outcome,
            Err(panic) => Err(walk_panic_failure(task, panic.as_ref())),
        };

        self.task.take();
        let outcome = match outcome {
            Ok(ready) => ready,
            Err(error) => {
                session.load_runtime.clear_walk();
                frame.map_load_failed.push(error);
                return;
            }
        };
        let Some(mut ready) = outcome else {
            session.load_runtime.clear_walk();
            diag::info!(World, "match load: canceled walk returned nothing prepared");
            return;
        };
        session.load_runtime.finish_walk();
        let Some(prepared) = ready.prepared.as_mut() else {
            return;
        };
        let Some(namespace) = prepared.prepared_map.namespace else {
            diag::error!(World, "prepared match has no family");
            return;
        };
        let map_sound = PreparedMatchSound {
            namespace,
            match_key: ready.match_key,
            zone: ready.zone.clone(),
            common_profile_id: prepared.materials.common_profile_id,
            gaps: prepared.sound_gaps,
            sound: prepared
                .sound
                .take()
                .unwrap_or_else(|| Err("the map zone never opened".to_owned())),
        };
        if loading(frame) {
            session.prepared_match_sound = Some(map_sound);
            session.prepared_match_ready = Some(ready);
        }
    }

    pub fn cancel(&mut self, frame: &mut FrameState) {
        if let Some(task) = self.task.take() {
            task.progress.cancel();
            frame.retiring.hand_over(task);
        }
    }
}

fn walk_panic_failure(task: &MatchLoadTask, panic: &(dyn std::any::Any + Send)) -> MapLoadFailed {
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message");
    diag::error!(
        World,
        "match load: walk `{}` panicked: {message} — reported as a failed map load",
        task.zone
    );
    frame::MapLoadFailed {
        match_key: task.match_key,
        zone: task.zone.clone(),
        error: format!("The load stopped on an internal error: {message}"),
    }
}
