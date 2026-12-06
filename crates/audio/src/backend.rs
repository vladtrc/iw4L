use frame::FrameState;
use frame::pose::LocalPose;
use glam::prelude::*;
use net::NetState;

pub(crate) use crate::render_core::AudioScope;
use crate::AudioState;

fn event_context(frame: &FrameState, net: &NetState) -> Option<crate::event::EventContext> {
    let in_killcam = frame.view_subject.in_killcam();
    let local = net.local_present_client.0;
    let tick = net.presented.snapshot().map(|snapshot| {
        if in_killcam {
            snapshot.view_tick(local).0
        } else {
            net.last_adopted
                .next()
                .map_or(snapshot.tick.0, |latest| latest.tick.0.max(snapshot.tick.0))
        }
    })?;
    let local_life = {
        let snapshot = if in_killcam {
            net.presented.snapshot()
        } else {
            net.last_adopted.next().or_else(|| net.presented.snapshot())
        };
        snapshot
            .and_then(|snapshot| crate::event::viewmodel_life(snapshot, local))
            .map(|life| (local.0, life.0))
    };
    Some(crate::event::EventContext {
        killcam: in_killcam,
        local_life,
        tick,
        owner_tick: net
            .client_prediction
            .0
            .history()
            .newest()
            .map(|latest| latest.tick.0),
    })
}

pub(crate) fn publish_audio_context(frame: &FrameState, net: &NetState, audio: &AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    runtime.set_match_paused(frame.game_paused);
    runtime.set_event_context(event_context(frame, net));
    let media_service = audio
        .clip_store
        .as_ref()
        .map(|clips| clips.service())
        .or_else(|| {
            if asset_transport::iwpack::selected_pack_active() {
                return None;
            }
            audio
                .frontend_audio
                .as_ref()
                .map(|frontend| frontend.clips.service())
        });
    runtime.set_media_service(media_service);
    runtime.set_cue_mix(Some(crate::cue_execution::CueMix {
        gain: audio.script_audio_mix.gain.clone(),
        channels: audio.channel_audio_mix.bindings(),
        rates: audio.sound_time_scale.bindings(),
    }));
    let pose = frame.audio_listener_pose.0.as_ref();
    runtime.set_listener(pose.map(|pose| {
        listener_snapshot(pose, Some(&net.client_level), net.presented.snapshot())
    }));
}

pub fn shutdown_runtime(audio: &mut AudioState) {
    let Some(runtime) = audio.runtime.take() else {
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
pub struct AudioSubmissionRuntime;

impl AudioSubmissionRuntime {
    pub fn submit(&mut self, frame: &FrameState, net: &NetState, audio: &AudioState) {
        let Some(runtime) = audio.runtime.as_ref() else {
            return;
        };
        let pose = frame.audio_listener_pose.0;
        runtime.set_listener(pose.as_ref().map(|pose| {
            listener_snapshot(pose, Some(&net.client_level), net.presented.snapshot())
        }));
        runtime.set_master_volume(frame.settings.master_volume);
        let mut desired = Vec::new();
        desired.extend(audio.destructible_sources.desired.iter().cloned());
        desired.extend(
            audio
                .projectile_loops
                .loops
                .values()
                .map(|source| source.source.clone()),
        );
        desired.extend(
            audio
                .flame_streams
                .streams
                .values()
                .filter_map(|stream| stream.source.clone()),
        );
        desired.extend(audio.map_sources.desired.iter().cloned());
        desired.extend(audio.menu_sources.source.iter().cloned());
        desired.extend(audio.shellshock_sources.source.iter().cloned());
        desired.extend(audio.breath_sources.source.iter().cloned());
        runtime.set_sources(desired);
    }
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
