//! The single background session load: asset products, atlas preparation and
//! sound composition complete before publication to the main schedule.
use asset_transport::progress::LoadProgress;
use assets::session_load::{
    MatchLoadOutcome, PreparedMatch, atlas_load, load_prepared_match_with_atlas,
};
use assets::{LoadRuntime, MapLoadProcess, MatchLoadAccepted, MergedMap, PreparedMatchSound};
use async_task::Task;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::ScopeApp;
use frame::{ClientSet, LaunchIdentity, MapLoadApproved, MapLoadFailed};
use futures_lite::future;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MapLoadApproval;

fn approve_map_load(
    mut commands: Commands,
    mut approved: MessageReader<MapLoadApproved>,
    mut failed: MessageWriter<MapLoadFailed>,
    identity: Res<LaunchIdentity>,
    role: Res<frame::RuntimeRole>,
    dvars: Res<frame::UiMenuDvars>,
    server_families: Option<Res<frame::AssetFamilies>>,
) {
    for request in approved.read() {
        match assets::resolve_map_load(
            request,
            &identity,
            role.value,
            &dvars,
            server_families.as_deref().map(|value| &value.value),
        ) {
            Ok(candidate) => {
                commands.queue(move |world: &mut World| {
                    world.resource_mut::<frame::FrameValue<LoadRuntime>>().request = Some(candidate)
                });
            }
            Err(error) => {
                failed.write(MapLoadFailed::wrap(error));
            }
        }
    }
}

fn loading(world: &World) -> bool {
    world.resource::<frame::LifecycleState>().scope == frame::MatchScope::Loading
}

struct MatchLoadTask {
    task: Task<Result<Option<PreparedMatchReady>, MapLoadFailed>>,
    match_key: frame::MatchKey,
    zone: String,
    progress: LoadProgress,
}

#[derive(Resource)]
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
    pub fn start(&mut self, world: &mut World) {
        if self.task.is_some()
            || !world
                .get_resource::<frame::LifecycleState>()
                .is_some_and(|scope| scope.scope == frame::MatchScope::Loading)
            || world
                .get_resource::<frame::Retiring>()
                .is_some_and(|retiring| retiring.busy())
        {
            return;
        }
        let Some(request) = world
            .get_resource::<frame::FrameValue<LoadRuntime>>()
            .and_then(|load| load.request.as_ref())
        else {
            return;
        };
        if let Some(error) = request.zone_ff.as_ref().err() {
            let failed = MapLoadFailed::wrap(frame::MapLoadFailedValue {
                match_key: request.match_key,
                zone: request.zone.clone(),
                error: error.clone(),
            });
            let mut load = world.resource_mut::<frame::FrameValue<LoadRuntime>>();
            load.request = None;
            load.clear_walk();
            world.write_message(failed);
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
        let games = world
            .get_resource::<LaunchIdentity>()
            .map(|identity| asset_transport::GamesRoot(identity.games_root.clone()));
        let atlas = atlas_load(games.as_ref(), request.merged.as_ref());
        let merged = request.merged.clone();
        match merged.clone() {
            Some(merged) => world.insert_resource(frame::FrameValue::wrap(merged)),
            None => {
                world.remove_resource::<frame::FrameValue<MergedMap>>();
            }
        }
        let task = assets::spawn_load(async move {
            let sound_path = zone_ff.clone();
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
                    let atlas = atlas.map_err(|error| {
                        MapLoadFailed::wrap(frame::MapLoadFailedValue {
                            match_key,
                            zone: zone.clone(),
                            error,
                        })
                    })?;
                    prepared.sound = Some(match (games, sound_path) {
                        (Some(games), Ok(path)) => {
                            let sources = asset_audio::gather_sound_sources_for_profile(
                                &games,
                                &path,
                                prepared.profile,
                                |ns| families.enabled(ns.as_str()),
                            );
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
                            );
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
                MatchLoadOutcome::Refused(error) => {
                    Err(MapLoadFailed::wrap(frame::MapLoadFailedValue {
                        match_key,
                        zone,
                        error,
                    }))
                }
            }
        });
        let mut load = world.resource_mut::<frame::FrameValue<LoadRuntime>>();
        load.mark_started();
        load.process = Some(process);
        load.accepted = Some(MatchLoadAccepted {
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

    pub fn poll(&mut self, world: &mut World) {
        if self.task.is_none() {
            return;
        }
        if !loading(world) {
            self.cancel(world);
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

        world.resource_mut::<frame::FrameValue<LoadRuntime>>().clear_walk();
        self.task.take();
        let outcome = match outcome {
            Ok(ready) => ready,
            Err(error) => {
                world.write_message(error);
                return;
            }
        };
        let Some(mut ready) = outcome else {
            diag::info!(World, "match load: canceled walk returned nothing prepared");
            return;
        };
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
        if loading(world) {
            frame::scope::insert(world, frame::FrameValue::wrap(map_sound), frame::MatchScope::Loading);
            frame::scope::insert(world, ready, frame::MatchScope::Loading);
        }
    }

    pub fn cancel(&mut self, world: &mut World) {
        if let Some(task) = self.task.take() {
            task.progress.cancel();
            if let Some(mut retiring) = world.get_resource_mut::<frame::Retiring>() {
                retiring.hand_over(task);
            }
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
    MapLoadFailed::wrap(frame::MapLoadFailedValue {
        match_key: task.match_key,
        zone: task.zone.clone(),
        error: format!("The load stopped on an internal error: {message}"),
    })
}

pub(crate) fn register(app: &mut App) {
    if !app.is_plugin_added::<frame::ScopePlugin>() {
        app.add_plugins(frame::ScopePlugin);
    }
    app.on_scope_exit(frame::MatchScope::Loading, |world| {
        if let Some(mut load) = world.get_resource_mut::<frame::FrameValue<LoadRuntime>>() {
            load.cancel_pending();
        }
    });
    app.add_systems(
        PreUpdate,
        approve_map_load
            .in_set(MapLoadApproval)
            .after(frame::SessionSwapApplied)
            .in_set(ClientSet::Load),
    );
    app.init_resource::<frame::FrameValue<LoadRuntime>>();
}
