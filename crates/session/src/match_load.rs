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

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MatchLoadDispatch;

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
            *role,
            &dvars,
            server_families.as_deref(),
        ) {
            Ok(candidate) => {
                commands.queue(move |world: &mut World| {
                    world.resource_mut::<LoadRuntime>().request = Some(candidate)
                });
            }
            Err(error) => {
                failed.write(error);
            }
        }
    }
}

fn loading(world: &World) -> bool {
    world.resource::<frame::LifecycleState>().scope == frame::MatchScope::Loading
}

#[derive(Resource)]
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

fn start_match_load(
    mut commands: Commands,
    identity: Option<Res<LaunchIdentity>>,
    mut load: ResMut<LoadRuntime>,
    busy: Option<Res<MatchLoadTask>>,
    retiring: Option<Res<frame::Retiring>>,
    mut failed: MessageWriter<MapLoadFailed>,
) {
    let Some(request) = load.request.as_ref() else {
        return;
    };
    if busy.is_some() {
        return;
    }
    if retiring.as_ref().is_some_and(|retiring| retiring.busy()) {
        return;
    }
    if let Some(error) = request.zone_ff.as_ref().err() {
        failed.write(MapLoadFailed {
            match_key: request.match_key,
            zone: request.zone.clone(),
            error: error.clone(),
        });
        load.request = None;
        load.clear_walk();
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
    // The process outlives the overlay and every task this spawns: it is what
    // the table reads, what admission finishes, and what the bench still has
    // once the screen is gone.
    let process = MapLoadProcess::new(match_key, zone.clone(), cancel_handle.clone());
    commands.queue(move |world: &mut World| {
        if loading(world) {
            world.resource_mut::<LoadRuntime>().process = Some(process);
        }
    });

    let families = request.families.clone();
    let accepted_families = families.clone();
    let games = identity.map(|identity| asset_transport::GamesRoot(identity.games_root.clone()));
    let atlas = atlas_load(games.as_ref(), request.merged.as_ref());
    let merged = request.merged.clone();
    let publish_merged = merged.clone();
    commands.queue(move |world: &mut World| match publish_merged {
        Some(merged) => world.insert_resource(merged),
        None => {
            world.remove_resource::<MergedMap>();
        }
    });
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
                let atlas = atlas.map_err(|error| MapLoadFailed {
                    match_key,
                    zone: zone.clone(),
                    error,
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
                        prepared.script_sound_aliases = Some(bank.catalog.script_alias_looping());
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
            MatchLoadOutcome::Refused(error) => Err(MapLoadFailed {
                match_key,
                zone,
                error,
            }),
        }
    });
    load.mark_started();
    commands.queue(move |world: &mut World| {
        if !loading(world) {
            return;
        }
        world.resource_mut::<LoadRuntime>().accepted = Some(MatchLoadAccepted {
            match_key,
            zone: zone_accepted,
            families: accepted_families,
        });
    });
    commands.queue(move |world: &mut World| {
        if !loading(world) {
            cancel_handle.cancel();
            return;
        }
        frame::scope::insert(
            world,
            MatchLoadTask {
                task,
                match_key,
                zone: zone_task,
                progress: cancel_handle,
            },
            frame::MatchScope::Loading,
        );
    });
}

fn poll_match_load(
    mut commands: Commands,
    mut task: Option<ResMut<MatchLoadTask>>,
    mut load: ResMut<LoadRuntime>,
    mut failed: MessageWriter<MapLoadFailed>,
) {
    let Some(task) = task.as_deref_mut() else {
        return;
    };

    let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        future::block_on(future::poll_once(&mut task.task))
    }));
    let outcome = match polled {
        Ok(None) => return,
        Ok(Some(outcome)) => outcome,
        Err(panic) => Err(walk_panic_failure(task, panic.as_ref())),
    };

    load.clear_walk();
    commands.remove_resource::<MatchLoadTask>();
    let outcome = match outcome {
        Ok(ready) => ready,
        Err(error) => {
            failed.write(error);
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
    commands.queue(move |world: &mut World| {
        if !loading(world) {
            return;
        }
        frame::scope::insert(world, map_sound, frame::MatchScope::Loading);
        frame::scope::insert(world, ready, frame::MatchScope::Loading);
    });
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
    MapLoadFailed {
        match_key: task.match_key,
        zone: task.zone.clone(),
        error: format!("The load stopped on an internal error: {message}"),
    }
}

pub(crate) fn register(app: &mut App) {
    if !app.is_plugin_added::<frame::ScopePlugin>() {
        app.add_plugins(frame::ScopePlugin);
    }
    app.on_scope_exit(frame::MatchScope::Loading, |world| {
        world
            .run_system_cached(cancel_loading)
            .expect("lifecycle cancel_loading");
    });
    app.add_systems(
        PreUpdate,
        approve_map_load
            .in_set(MapLoadApproval)
            .after(frame::SessionSwapApplied)
            .in_set(ClientSet::Load),
    );
    app.init_resource::<LoadRuntime>().add_systems(
        PreUpdate,
        (
            start_match_load.run_if(frame::scope::in_scope(frame::MatchScope::Loading)),
            poll_match_load.after(start_match_load),
        )
            .in_set(MatchLoadDispatch)
            .after(MapLoadApproval)
            .after(frame::SessionSwapApplied)
            .in_set(ClientSet::Load),
    );
}

fn cancel_loading(task: Option<Res<MatchLoadTask>>, mut load: ResMut<LoadRuntime>) {
    if let Some(task) = task {
        task.progress.cancel();
    }
    load.cancel_pending();
}
