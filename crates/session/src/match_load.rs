//! The single background session load: asset products, atlas preparation and
//! sound composition complete before publication to the main schedule.
use asset_transport::progress::LoadProgress;
use assets::session_load::{
    MatchLoadOutcome, PreparedMatch, atlas_load, load_prepared_match_with_atlas,
};
use assets::{MatchLoadAccepted, PreparedMatchSound};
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
    for approved in approved {
        session
            .load_runtime
            .queue_resolution(assets::PendingMapResolution {
                approved,
                identity: identity.clone(),
                role: frame.role,
                dvars: frame.ui_menu_dvars.clone(),
                server_families: frame.asset_families.clone(),
                progress: LoadProgress::new(),
            });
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

struct ResolveTask {
    task: Task<Result<assets::MatchLoadRequest, MapLoadFailed>>,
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
    resolution: Option<ResolveTask>,
    task: Option<MatchLoadTask>,
}

impl LoadTaskRuntime {
    pub fn start(&mut self, frame: &mut FrameState, session: &mut crate::SessionState) {
        if self.task.is_some()
            || self.resolution.is_some()
            || frame.lifecycle.scope != frame::MatchScope::Loading
            || frame.retiring.busy()
        {
            return;
        }
        if let Some(pending) = session.load_runtime.unresolved.take() {
            let match_key = pending.approved.match_key;
            let zone = pending.approved.zone.clone();
            let progress = pending.progress.clone();
            session.load_runtime.mark_resolving();
            session
                .load_runtime
                .ensure_process(match_key, &zone, &progress);
            let task = assets::spawn_load(async move { pending.resolve() });
            self.resolution = Some(ResolveTask {
                task,
                match_key,
                zone,
                progress,
            });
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
        let families = request.families.clone();
        let accepted_families = families.clone();
        let games = frame
            .launch_identity
            .as_ref()
            .map(|identity| asset_transport::GamesRoot(identity.games_root.clone()));
        let atlas = atlas_load(games.as_ref(), request.merged.as_ref());
        let merged = request.merged.clone();
        session
            .load_runtime
            .ensure_process(match_key, &zone, &cancel_handle);
        session.merged_map = merged.clone();
        let task = assets::spawn_load(async move {
            match load_prepared_match_with_atlas(
                zone_ff,
                common_mp,
                progress.clone(),
                families.clone(),
                atlas,
                profile,
                games,
                &zone,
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
        if let Some(resolution) = self.resolution.as_mut() {
            if !loading(frame) {
                self.cancel(frame);
                return;
            }
            let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                future::block_on(future::poll_once(&mut resolution.task))
            }));
            let outcome = match polled {
                Ok(None) => return,
                Ok(Some(outcome)) => outcome,
                Err(panic) => Err(load_panic_failure(
                    resolution.match_key,
                    &resolution.zone,
                    panic.as_ref(),
                )),
            };
            let resolution = self.resolution.take().expect("resolution task");
            session.load_runtime.finish_walk();
            if resolution.progress.is_canceled() || session.load_runtime.unresolved.is_some() {
                return;
            }
            match outcome {
                Ok(request) => session.load_runtime.request = Some(request),
                Err(error) => frame.map_load_failed.push(error),
            }
            return;
        }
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
            Err(panic) => Err(load_panic_failure(
                task.match_key,
                &task.zone,
                panic.as_ref(),
            )),
        };

        let task = self.task.take().expect("load task");
        if task.progress.is_canceled() || session.load_runtime.unresolved.is_some() {
            session.load_runtime.clear_walk();
            return;
        }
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
            common_profile_id: prepared.materials.common_profile_id,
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
        if let Some(resolution) = self.resolution.take() {
            resolution.progress.cancel();
            frame.retiring.hand_over(resolution);
        }
        if let Some(task) = self.task.take() {
            task.progress.cancel();
            frame.retiring.hand_over(task);
        }
    }
}

fn load_panic_failure(
    match_key: frame::MatchKey,
    zone: &str,
    panic: &(dyn std::any::Any + Send),
) -> MapLoadFailed {
    let message = panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("no message");
    diag::error!(
        World,
        "match load: walk `{}` panicked: {message} — reported as a failed map load",
        zone
    );
    frame::MapLoadFailed {
        match_key,
        zone: zone.to_owned(),
        error: format!("The load stopped on an internal error: {message}"),
    }
}
