use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use ::replay::{
    CLIP_DEMO_FILE, CLIP_DUMP_FILE, CLIP_MANIFEST_FILE, ClipRing, MatchRecordIdentity, Recording,
    ReplaySession, ReplayState,
};
use frame::{FrameState, LaunchIdentity, RuntimeRole};
use net::{AuthorityWorld, NetState};
use render_frontend::composition::RenderState;
use render_frontend::RenderFrontendState;
use render_frontend::scene::RenderSceneState;

use crate::{ConsoleCommand, ConsoleDomain};

use super::state_dump::{
    audio_dump_section, persist_bytes_atomic, portal_dump_section, state_dump_body,
};

#[expect(
    clippy::too_many_arguments,
    reason = "Explicit domain state references replace World lookup."
)]
pub(crate) fn route_replay_commands(
    commands: &[ConsoleCommand],
    frame: &FrameState,
    net: &NetState,
    audio: &audio::AudioState,
    scene: &RenderSceneState,
    frontend: &RenderFrontendState,
    render: &RenderState,
    session: &mut ::session::SessionState,
    replay: &mut ReplayState,
    console: &mut ConsoleDomain,
) {
    let identity = frame.launch_identity.as_ref().map(|v| v.get());
    let merged = session.merged_map.as_ref();
    let role = frame.role;

    for cmd in commands {
        match cmd.name.as_str() {
            "demo" | "play" => match cmd.args.as_slice() {
                [name] => {
                    match arm_playback(
                        identity,
                        &mut replay.session,
                        &mut replay.pending_arm,
                        &mut session.session_swap_request,
                        name,
                        false,
                    ) {
                        Ok(PlaybackArmed { zone, stopped }) => {
                            if let Some(stopped) = stopped {
                                console.echo_line(format!("demo: {stopped}"));
                            }
                            replay.pending_arm.control = None;
                            console.echo_line(format!("demo: `{name}` zone `{zone}`"));
                        }
                        Err(error) => {
                            console.dispatch.release();
                            console.echo_line(format!("demo: {error}"));
                        }
                    }
                }
                _ => {
                    console.dispatch.release();
                    console.echo_line("usage: demo <name>");
                }
            },

            "render" => {
                let (name, fps) = match super::film::parse_render_args(&cmd.args) {
                    Ok(parsed) => parsed,
                    Err(usage) => {
                        console.echo_line(usage);
                        continue;
                    }
                };
                let Some(artifacts) = identity.map(|identity| &identity.artifacts) else {
                    console
                        .echo_line("render: launch identity missing (artifacts path unknown)");
                    continue;
                };
                let film = match super::film::FilmRender::prepare(artifacts, name, fps) {
                    Ok(film) => film,
                    Err(error) => {
                        console.echo_line(format!("render: {error}"));
                        if std::env::var_os("IW4L_FILM_BATCH").is_some() {
                            frame.exit.request(1);
                        }
                        continue;
                    }
                };
                match arm_playback(
                    identity,
                    &mut replay.session,
                    &mut replay.pending_arm,
                    &mut session.session_swap_request,
                    name,
                    true,
                ) {
                    Ok(PlaybackArmed { zone, stopped }) => {
                        if let Some(stopped) = stopped {
                            console.echo_line(format!("render: {stopped}"));
                        }
                        // Held on the first tick until the frames settle, so
                        // the film starts at the recording's start.
                        replay.pending_arm.control = Some(::replay::PlaybackControl {
                            paused: true,
                            ..Default::default()
                        });
                        console.echo_line(format!(
                            "render: `{name}` zone `{zone}` → {} (quits when written)",
                            film.output().display()
                        ));
                        console.film_render = Some(film);
                    }
                    Err(error) => {
                        console.echo_line(format!("render: {error}"));
                        if std::env::var_os("IW4L_FILM_BATCH").is_some() {
                            frame.exit.request(1);
                        }
                    }
                }
            }

            "record" => {
                if cmd.args.len() > 1 {
                    console.echo_line("usage: record [name]");
                    continue;
                }
                if let Some(open) = replay.session.0.as_ref() {
                    console.echo_line(format!(
                        "record: already recording `{}` ({} ticks) — stoprecord first",
                        open.name(),
                        open.ticks()
                    ));
                    continue;
                }
                if role == RuntimeRole::Replay || replay.clip_ring.is_empty() {
                    console.echo_line("record: no live match ticks to record");
                    continue;
                }
                let Some(identity) = identity else {
                    console
                        .echo_line("record: launch identity missing (artifacts path unknown)");
                    continue;
                };
                // A merged map is played back by its name, which loads its
                // other worlds too.
                let zone = merged.map_or(identity.zone.as_str(), |merged| merged.recording_name());
                let Some(record_identity) =
                    record_identity(net.authority_world.as_ref(), Some(&net.client_level), zone)
                else {
                    console.echo_line("record: match identity unavailable");
                    continue;
                };
                let requested = cmd.args.first().map(String::as_str).unwrap_or("");
                match Recording::start_with_identity(
                    &identity.artifacts,
                    requested,
                    record_identity,
                ) {
                    Ok(open) => {
                        if let Some(merged) = merged
                            && let Err(error) = merged.save_recording_layout(
                                open.path(),
                                record_identity.zone_name().unwrap_or(zone),
                            )
                        {
                            console.echo_line(format!("record: layout save failed: {error}"));
                            continue;
                        }
                        console.echo_line(format!("record: writing {}", open.path().display()));
                        replay.session.0 = Some(open);
                    }
                    Err(error) => console.echo_line(format!("record: {error}")),
                }
            }

            "stoprecord" => {
                let Some(open) = replay.session.0.take() else {
                    console.echo_line("stoprecord: not recording");
                    continue;
                };
                match open.stop() {
                    Ok((ticks, path)) => console
                        .echo_line(format!("stoprecord: {ticks} ticks in {}", path.display())),
                    Err(error) => console.echo_line(format!("stoprecord: {error}")),
                }
            }
            "clip" => {
                if parse_clip_args(&cmd.args).is_err() {
                    console.echo_line("usage: clip");
                    continue;
                }
                if !frame.in_match() {
                    console.echo_line("clip: no live match");
                    continue;
                }
                let ring = &replay.clip_ring;
                let level = &net.client_level;
                if ring.is_empty() {
                    console.echo_line("clip: ring empty (0 ticks)");
                    continue;
                }
                let Some(identity) = identity else {
                    console.echo_line("clip: launch identity missing (artifacts path unknown)");
                    continue;
                };
                let mut audio_section = audio_dump_section(
                    Some(&audio.ready),
                    Some(&audio.start_decisions),
                    Some(&audio.missing_alias_gaps),
                    audio.clip_store.as_ref(),
                    audio.runtime.as_ref(),
                );
                audio_section.push_str(&portal_dump_section(
                    merged,
                    Some(&frontend.material_frame_inputs),
                    frontend.world_scene.as_ref(),
                    Some(&render.render_frame_diag),
                    scene.device(),
                    Some(&frontend.render_frame_products),
                ));
                match save_clip_package(
                    identity,
                    merged,
                    role,
                    net.authority_world
                        .as_ref()
                        .filter(|_| role.runs_authority()),
                    level,
                    (ring, Some(&net.local_command_capture)),
                    |captured_unix_ns| {
                        state_dump_body(
                            identity,
                            captured_unix_ns,
                            role.runs_authority().then_some(&net.authority_clock),
                            net.authority_world
                                .as_ref()
                                .filter(|_| role.runs_authority()),
                            Some(&net.presented),
                            Some(&audio_section),
                        )
                    },
                ) {
                    Ok(id) => console.echo_line(format!("clip: {id}")),
                    Err(error) => console.echo_line(format!("clip: {error}")),
                }
            }
            _ => {}
        }
    }
}

struct PlaybackArmed {
    zone: String,
    /// The recording that was open and is finished first.
    stopped: Option<String>,
}

/// Finish any open recording, open `name` and request the swap into it.
fn arm_playback(
    identity: Option<&LaunchIdentity>,
    recorder: &mut ReplaySession,
    theater: &mut ::replay::PendingReplayArm,
    map_transition: &mut ::session::SessionSwapRequest,
    name: &str,
    quit_on_end: bool,
) -> Result<PlaybackArmed, String> {
    let identity =
        identity.ok_or_else(|| "launch identity missing (artifacts path unknown)".to_owned())?;
    let stopped = recorder.0.take().map(|open| match open.stop() {
        Ok((ticks, path)) => format!(
            "stoprecord {ticks} ticks in {} before playback",
            path.display()
        ),
        Err(error) => format!("stoprecord failed: {error}"),
    });
    let playback =
        ::replay::Playback::open(&identity.artifacts, name).map_err(|error| error.to_string())?;
    let zone = playback
        .identity()
        .zone_name()
        .map(str::to_owned)
        .ok_or_else(|| {
            format!(
                "`{name}` has no zone in the header — re-record, or: make play {name} ZONE=<map>"
            )
        })?;
    assets::MergedMap::install_recording_layout(&identity.artifacts, playback.path(), &zone)?;
    theater.playback = Some(playback);
    theater.quit_on_end = quit_on_end;
    theater.in_place = false;
    if let Err(error) = map_transition.request_demo(name.to_owned(), zone.clone(), quit_on_end) {
        theater.playback = None;
        return Err(error);
    }
    Ok(PlaybackArmed { zone, stopped })
}

fn parse_clip_args(args: &[String]) -> Result<(), String> {
    if args.is_empty() {
        Ok(())
    } else {
        Err("usage: clip".into())
    }
}

fn allocate_clip_dir(artifacts: &Path) -> Result<(String, PathBuf), String> {
    for _ in 0..8 {
        let id = ::replay::new_ulid().map_err(|error| error.to_string())?;
        match ::replay::create_clip_dir(artifacts, &id) {
            Ok(dir) => return Ok((id, dir)),
            Err(::replay::ReplayError::Io(error)) if error.kind() == ErrorKind::AlreadyExists => {
                continue;
            }
            Err(error) => return Err(error.to_string()),
        }
    }
    Err("could not allocate a unique ULID directory".into())
}

fn save_clip_package(
    identity: &LaunchIdentity,
    merged: Option<&assets::MergedMap>,
    role: RuntimeRole,
    world: Option<&AuthorityWorld>,
    level: &net::ClientLevel,
    (ring, inputs): (&ClipRing, Option<&net::LocalCommandCapture>),
    capture_dump: impl FnOnce(u128) -> String,
) -> Result<String, String> {
    let recording_zone = merged.map_or(identity.zone.as_str(), |merged| merged.recording_name());
    let (id, dir) = allocate_clip_dir(&identity.artifacts)?;
    let captured_unix_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| format!("system clock is before UNIX epoch: {error}"))?
        .as_nanos();
    let result = (|| {
        let demo_path = dir.join(CLIP_DEMO_FILE);
        let dump_path = dir.join(CLIP_DUMP_FILE);
        let record_identity =
            record_identity(world, Some(level), recording_zone).expect("clip has a client level");
        if let Some(merged) = merged {
            merged.save_recording_layout(
                &demo_path,
                record_identity.zone_name().unwrap_or(recording_zone),
            )?;
        }
        let mut recording = Recording::start_at_path(demo_path.clone(), record_identity)
            .map_err(|error| error.to_string())?;
        recording
            .record_clip_ring(ring)
            .map_err(|error| error.to_string())?;
        let (ticks, _) = recording.stop().map_err(|error| error.to_string())?;
        let body = capture_dump(captured_unix_ns);
        persist_bytes_atomic(&dump_path, &body)?;
        persist_bytes_atomic(
            &dir.join(super::clip_inputs::FILE_NAME),
            &super::clip_inputs::export(ring, inputs)?,
        )?;
        let mut manifest = ::replay::clip_manifest(
            &id,
            ticks,
            ring.duration_ms(),
            recording_zone,
            captured_unix_ns,
        );
        let source = if role == RuntimeRole::Dedicated {
            "authority"
        } else {
            "received"
        };
        manifest.push_str(&format!(
            "source = {source:?}\nrole = {:?}\nusercmds = {:?}\n",
            identity.role_label,
            super::clip_inputs::FILE_NAME
        ));
        persist_bytes_atomic(&dir.join(CLIP_MANIFEST_FILE), &manifest)?;
        ::replay::rewrite_latest_symlink(&identity.artifacts, &id)
            .map_err(|error| error.to_string())?;
        Ok(id)
    })();
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    result
}

fn record_identity(
    world: Option<&AuthorityWorld>,
    level: Option<&net::ClientLevel>,
    zone: &str,
) -> Option<MatchRecordIdentity> {
    if let Some(world) = world {
        return Some(MatchRecordIdentity::from_world_on_zone(&world.0, zone));
    }
    let level = level?;
    let mut identity = MatchRecordIdentity {
        rng_scheme: sim::RNG_DOMAIN_SCHEME,
        root_seed: level.root_seed,
        content_digest: level.content_digest,
        ..Default::default()
    };
    identity.set_zone(zone);
    Some(identity)
}
