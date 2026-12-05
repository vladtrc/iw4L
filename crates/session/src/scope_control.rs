use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::world::CommandQueue;
use frame::ScopeApp;
use frame::{MatchScope, RoundPhase};

pub type ScopeControl = frame::FrameValue<runtime_contracts::ScopeRequests<CommandQueue>>;

pub(crate) fn accepts_install(world: &World, key: frame::MatchKey) -> bool {
    world.resource::<crate::SessionSwapRequest>().can_install()
        && (key.is_none()
            || world
                .get_resource::<net::MasterBridge>()
                .is_some_and(|bridge| {
                    let state = bridge.state();
                    state.in_match() && state.identity().match_key() == key
                }))
}

fn resolve_scope(world: &mut World) {
    let decision = world.resource_mut::<ScopeControl>().take_decision();
    if let Some(target) = decision.target {
        if target == MatchScope::Absent {
            if let Some(request) = world
                .get_resource_mut::<assets::LoadRuntime>()
                .and_then(|mut load| load.request.take())
            {
                request.progress.cancel();
                world.resource_mut::<frame::Retiring>().hand_over(request);
            }
            world
                .resource_mut::<Messages<frame::MapLoadApproved>>()
                .clear();
            world
                .resource_mut::<Messages<frame::MapLoadFailed>>()
                .clear();
        }
        if target != MatchScope::Live {
            if let Some(install) = world.resource_mut::<ScopeControl>().take_install() {
                world.resource_mut::<frame::Retiring>().hand_over(install);
            }
            world.resource_mut::<InstallAnnouncement>().1 = None;
            frame::scope::discard_staging(world);
            let announcement = std::mem::take(&mut world.resource_mut::<InstallAnnouncement>().0);
            world
                .resource_mut::<frame::Retiring>()
                .hand_over(announcement);
        }
        if target == MatchScope::Live {
            if let Some((key, mut install)) = world.resource_mut::<ScopeControl>().take_install() {
                if !accepts_install(world, key) {
                    world.resource_mut::<frame::Retiring>().hand_over(install);
                    return;
                }
                if world.resource::<frame::RuntimeRole>().runs_client()
                    && !world.contains_resource::<audio::AudioSilent>()
                    && audio::prepared_match_audio_key(world) != Some(key)
                {
                    world
                        .resource_mut::<Messages<frame::MapLoadFailed>>()
                        .write(frame::MapLoadFailed::wrap(frame::MapLoadFailedValue {
                            match_key: key,
                            zone: String::new(),
                            error: "Prepared audio does not belong to the current load".into(),
                        }));
                    world.resource_mut::<frame::Retiring>().hand_over(install);
                    return;
                }
                world.resource_mut::<InstallAnnouncement>().1 = Some(key);
                install.apply(world);
            } else {
                return;
            }
        }
        world
            .resource_mut::<frame::LifecycleState>()
            .request_scope(target);
    }
    if let Some(round) = decision.round
        && world.resource::<frame::LifecycleState>().round.is_some()
    {
        world
            .resource_mut::<frame::LifecycleState>()
            .request_round(round);
    }
}

#[derive(Resource, Default)]
pub(crate) struct InstallAnnouncement(pub CommandQueue, pub Option<frame::MatchKey>);

fn announce_install(world: &mut World) {
    let (mut queue, key) = {
        let mut announcement = world.resource_mut::<InstallAnnouncement>();
        (std::mem::take(&mut announcement.0), announcement.1.take())
    };
    if key.is_none_or(|key| !accepts_install(world, key)) {
        world.resource_mut::<frame::Retiring>().hand_over(queue);
        world
            .resource_mut::<frame::LifecycleState>()
            .request_scope(MatchScope::Loading);
        return;
    }
    queue.apply(world);
}

pub(crate) fn register(app: &mut App) {
    if !app.is_plugin_added::<frame::ScopePlugin>() {
        app.add_plugins(frame::ScopePlugin);
    }
    app.staged::<frame::WorldProducts>(MatchScope::Live)
        .staged::<crate::LiveWorldIdentity>(MatchScope::Live)
        .staged::<render_frontend::prepare::scene::world::WorldScene>(MatchScope::Live)
        .staged::<crate::SessionContentManifest>(MatchScope::Live)
        .staged::<MatchUiImages>(MatchScope::Live)
        .scoped::<RoundClock>(frame::Timeline::Live)
        .init_resource::<ScopeControl>()
        .init_resource::<InstallAnnouncement>()
        .add_systems(
            Update,
            follow_round
                .in_set(frame::InMatch)
                .in_set(frame::ClientSet::Present)
                .after(net::publish_presented),
        )
        .add_systems(Last, resolve_scope)
        .on_scope_enter(MatchScope::Live, frame::ScopeEnterPhase::Derive, |world| {
            world
                .run_system_cached(publish_ui_images)
                .expect("lifecycle publish_ui_images");
        })
        .on_scope_exit(MatchScope::Live, |world| {
            world
                .run_system_cached(release_ui_images)
                .expect("lifecycle release_ui_images");
        })
        .on_scope_enter(
            MatchScope::Live,
            frame::ScopeEnterPhase::Announce,
            |world| {
                world
                    .run_system_cached(announce_install)
                    .expect("lifecycle announce_install");
            },
        );
}

#[derive(Resource, Default)]
struct RoundClock(Option<(u32, bool)>);

fn follow_round(
    adopted: Res<net::LastAdoptedSnapshot>,
    mut clock: ResMut<RoundClock>,
    mut control: ResMut<ScopeControl>,
) {
    let Some(snapshot) = adopted.next() else {
        return;
    };
    let playing = snapshot.meta.phase == sim::MatchPhase::Playing;
    let next = (snapshot.meta.round_serial, playing);
    if clock.0 == Some(next) {
        return;
    }
    if playing {
        control.begin_round();
    } else {
        control.end_round();
    }
    clock.0 = Some(next);
}

#[derive(Resource)]
pub(crate) struct MatchUiImages(pub asset_material::UiImagePublication);

fn publish_ui_images(world: &mut World) {
    let publication = world.resource::<MatchUiImages>().0.clone();
    if let Some(previous) = world.remove_resource::<assets::ActiveUiImages>() {
        world.resource_mut::<frame::Retiring>().hand_over(previous);
    }
    world.insert_resource(assets::ActiveUiImages(publication));
}

fn release_ui_images(world: &mut World) {
    if let Some(publication) = world.remove_resource::<assets::ActiveUiImages>() {
        world
            .resource_mut::<frame::Retiring>()
            .hand_over(publication);
    }
}
