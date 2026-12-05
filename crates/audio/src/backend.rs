use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::ClientSet;
use frame::ScopeApp;
use frame::pose::LocalPose;
use glam::prelude::*;

pub(crate) use crate::render_core::AudioScope;
use crate::runtime::AudioRuntime;

use frame::MatchScope;

pub(crate) fn register(app: &mut App) {
    app.on_scope_exit(frame::Timeline::Live, stop_timeline_audio)
        .on_scope_exit(frame::Timeline::Killcam, stop_timeline_audio)
        .on_scope_exit(MatchScope::Live, release_audio);
    if !app.world().contains_resource::<AudioRuntime>() {
        let (runtime, worker) = AudioRuntime::start(!crate::AudioSilent::active());
        app.insert_resource(runtime).insert_resource(worker);
    }
    app.add_systems(
        Update,
        publish_audio_context
            .in_set(ClientSet::Predict)
            .after(frame::OwnerEventsPublished),
    );
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct AudioPresentation<'w> {
    presented: Option<Res<'w, net::PresentedSnapshot>>,
    local: Option<Res<'w, net::LocalPresentClient>>,
    adopted: Option<Res<'w, net::LastAdoptedSnapshot>>,
    prediction: Option<Res<'w, net::ClientPredictionState>>,
    view: Option<Res<'w, frame::ViewSubject>>,
}

impl AudioPresentation<'_> {
    fn event_context(&self) -> Option<crate::event::EventContext> {
        self.presented
            .as_ref()
            .and_then(|presented| {
                presented.snapshot().map(|snapshot| {
                    if self.view.as_ref().is_some_and(|view| view.in_killcam()) {
                        self.local
                            .as_ref()
                            .map_or(snapshot.tick, |local| snapshot.view_tick(local.0))
                            .0
                    } else {
                        self.adopted
                            .as_ref()
                            .and_then(|adopted| adopted.next())
                            .map_or(snapshot.tick.0, |latest| latest.tick.0.max(snapshot.tick.0))
                    }
                })
            })
            .map(|tick| crate::event::EventContext {
                killcam: self.view.as_ref().is_some_and(|view| view.in_killcam()),
                local_life: self.local.as_ref().and_then(|local| {
                    let snapshot = if self.view.as_ref().is_some_and(|view| view.in_killcam()) {
                        self.presented.as_ref()?.snapshot()?
                    } else {
                        self.adopted
                            .as_ref()
                            .and_then(|adopted| adopted.next())
                            .or_else(|| self.presented.as_ref()?.snapshot())?
                    };
                    crate::event::viewmodel_life(snapshot, local.0).map(|life| (local.0.0, life.0))
                }),
                tick,
                owner_tick: self
                    .prediction
                    .as_ref()
                    .and_then(|prediction| prediction.0.history().newest())
                    .map(|latest| latest.tick.0),
            })
    }

    fn snapshot(&self) -> Option<&sim::Snapshot> {
        self.presented.as_deref().and_then(|p| p.snapshot())
    }
}

#[derive(bevy_ecs::system::SystemParam)]
pub(crate) struct AudioMediaSource<'w> {
    clips: Option<Res<'w, crate::ClipStore>>,
    frontend: Option<Res<'w, crate::frontend::FrontendAudio>>,
}

impl AudioMediaSource<'_> {
    fn service(&self) -> Option<crate::clip_store::MediaService> {
        self.clips
            .as_ref()
            .map(|clips| clips.service())
            .or_else(|| {
                self.frontend
                    .as_ref()
                    .map(|frontend| frontend.clips.service())
            })
    }
}

type CueMixInputs<'w> = (
    Option<Res<'w, crate::script_mix::ScriptAudioMix>>,
    Option<Res<'w, crate::script_mix::ChannelAudioMix>>,
    Option<Res<'w, crate::time_scale::SoundTimeScale>>,
);

pub(crate) fn publish_audio_context(
    runtime: Res<AudioRuntime>,
    presentation: AudioPresentation,
    media: AudioMediaSource,
    (mix, channels, rates): CueMixInputs,
    listeners: Query<&LocalPose, With<crate::AmbientListener>>,
    level: Option<Res<net::ClientLevel>>,
    paused: Option<Res<frame::GamePaused>>,
) {
    runtime.set_match_paused(paused.is_some());
    runtime.set_event_context(presentation.event_context());
    runtime.set_media_service(media.service());
    runtime.set_cue_mix(
        mix.zip(channels)
            .zip(rates)
            .map(|((mix, channels), rates)| crate::cue_execution::CueMix {
                gain: mix.gain.clone(),
                channels: channels.bindings(),
                rates: rates.bindings(),
            }),
    );
    let mut listener = listeners.iter();
    let pose = listener.next();
    assert!(listener.next().is_none(), "more than one ambient listener");
    runtime.set_listener(
        pose.map(|pose| listener_snapshot(pose, level.as_deref(), presentation.snapshot())),
    );
}

pub fn shutdown_runtime(world: &mut World) {
    let Some(runtime) = world.remove_resource::<AudioRuntime>() else {
        return;
    };
    runtime.cancel_all();
    diag::info!(
        Audio,
        "audio: admissions queue_full={} logical_budget={} physical_budget={} concurrency={} cancelled={} stale_scope={} output_unavailable={}",
        runtime.rejection_count(crate::AdmissionFailure::QueueFull),
        runtime.rejection_count(crate::AdmissionFailure::LogicalBudget),
        runtime.rejection_count(crate::AdmissionFailure::PhysicalBudget),
        runtime.rejection_count(crate::AdmissionFailure::Concurrency),
        runtime.rejection_count(crate::AdmissionFailure::Cancelled),
        runtime.rejection_count(crate::AdmissionFailure::StaleScope),
        runtime.rejection_count(crate::AdmissionFailure::OutputUnavailable)
    );
    let stats = runtime.diagnostics();
    diag::info!(
        Audio,
        "audio: exit frames={} device_blocks={} null_blocks={} busy_blocks={} underruns={} peak={:.6} source_revision={} sources={} source_pending_layers={} source_rendered={} source_virtual={} source_dropped={}",
        stats.audio_frame,
        stats.device_blocks,
        stats.null_blocks,
        stats.busy_blocks,
        stats.device_underruns,
        stats.peak,
        stats.source_revision,
        stats.logical_sources,
        stats.pending_source_layers,
        stats.rendered_sources,
        stats.virtual_sources,
        stats.dropped_sources
    );
}

#[derive(Default)]
pub struct AudioSubmissionRuntime {
    queries: Option<AudioSubmissionQueries>,
}

struct AudioSubmissionQueries {
    listeners: QueryState<&'static LocalPose, With<crate::AmbientListener>>,
    projectiles: QueryState<&'static crate::projectile_loops::ProjectileLoop>,
    flames: QueryState<&'static crate::flame_loops::FlameStream>,
}

impl AudioSubmissionRuntime {
    pub fn submit(&mut self, world: &mut World) {
        if !world.contains_resource::<AudioRuntime>() {
            return;
        }
        let queries = self.queries.get_or_insert_with(|| AudioSubmissionQueries {
            listeners: world.query_filtered(),
            projectiles: world.query(),
            flames: world.query(),
        });
        let mut listener = queries.listeners.iter(world);
        let pose = listener.next();
        assert!(listener.next().is_none(), "more than one ambient listener");
        let runtime = world.resource::<AudioRuntime>();
        let level = world.get_resource::<net::ClientLevel>();
        let presented = world.get_resource::<net::PresentedSnapshot>();
        runtime.set_listener(
            pose.map(|pose| listener_snapshot(pose, level, presented.and_then(|p| p.snapshot()))),
        );
        if let Some(settings) = world.get_resource::<frame::GameSettings>() {
            runtime.set_master_volume(settings.master_volume);
        }
        let mut desired = Vec::new();
        if let Some(destructibles) =
            world.get_resource::<crate::destructible_loops::DestructibleSources>()
        {
            desired.extend(destructibles.desired.iter().cloned());
        }
        desired.extend(
            queries
                .projectiles
                .iter(world)
                .map(|source| source.source.clone()),
        );
        desired.extend(
            queries
                .flames
                .iter(world)
                .filter_map(|stream| stream.source.clone()),
        );
        if let Some(map) = world.get_resource::<crate::ambient::MapSources>() {
            desired.extend(map.desired.iter().cloned());
        }
        if let Some(menu) = world.get_resource::<crate::frontend::MenuSources>() {
            desired.extend(menu.source.iter().cloned());
        }
        if let Some(shellshock) = world.get_resource::<crate::shellshock::ShellshockSources>() {
            desired.extend(shellshock.source.iter().cloned());
        }
        if let Some(breath) = world.get_resource::<crate::breath::BreathSources>() {
            desired.extend(breath.source.iter().cloned());
        }
        runtime.set_sources(desired);
    }
}

fn release_audio(world: &mut World) {
    let Some(runtime) = world.get_resource::<AudioRuntime>() else {
        return;
    };
    runtime.reset_match_effects();
    runtime.stop_scope(AudioScope::MatchMusic);
    runtime.set_media_service(None);
    runtime.set_event_context(None);
    runtime.set_cue_mix(None);
}

fn stop_timeline_audio(world: &mut World) {
    let Some(runtime) = world.get_resource::<AudioRuntime>() else {
        return;
    };
    runtime.stop_scope(AudioScope::Match);
}

fn listener_snapshot(
    pose: &LocalPose,
    level: Option<&net::ClientLevel>,
    snapshot: Option<&sim::Snapshot>,
) -> crate::spatial::ListenerSnapshot {
    let origin_inches = crate::transform_inches(pose.translation);
    let portals = level
        .and_then(|level| level.content.atlas())
        .filter(|atlas| {
            !atlas.portals.is_empty()
                || matches!(atlas.space, asset_core::world_frame::SceneSpace::Shared(_))
        })
        .map(|atlas| {
            std::sync::Arc::new(crate::portal_space::PortalSpace::new(
                atlas,
                snapshot.map_or(&[], |s| {
                    s.meta.world_objects.portal_blocked_exits.as_slice()
                }),
                origin_inches,
            ))
        });
    crate::spatial::ListenerSnapshot {
        origin_inches,
        right: (pose.rotation * Vec3::X).to_array(),
        portals,
    }
}
