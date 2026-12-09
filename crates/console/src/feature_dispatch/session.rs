use frame::FrameState;
use net::NetState;

use crate::{ConsoleCommand, ConsoleDomain};

fn restart_zone(frame: &FrameState, session: &::session::SessionState) -> Option<String> {
    if frame.in_match()
        && let Some(merged) = session.merged_map.as_ref()
    {
        return Some(merged.recording_name().into());
    }
    session
        .content_manifest
        .as_ref()
        .and_then(|manifest| match &manifest.map {
            ::session::ManifestFact::Known(map) if frame.in_match() => {
                Some(format!("{}:{}", map.namespace.as_str(), map.name))
            }
            _ => None,
        })
}

fn can_leave(
    frame: &FrameState,
    net: &NetState,
    session: &::session::SessionState,
    replay: &::replay::ReplayState,
) -> bool {
    frame.in_match()
        || replay.playback.is_some()
        || session.session_swap_request.is_pending()
        || net.master_bridge.is_some()
}

pub(crate) fn route_session_commands(
    commands: &[ConsoleCommand],
    frame: &FrameState,
    net: &mut NetState,
    session: &mut ::session::SessionState,
    replay: &::replay::ReplayState,
    console: &mut ConsoleDomain,
) {
    for cmd in commands {
        match cmd.name.as_str() {
            "checkpoint_load" => {
                let result = if !cmd.args.is_empty() {
                    Err("usage: checkpoint_load".into())
                } else if frame.role != frame::RuntimeRole::Listen
                    || net
                        .master_bridge
                        .as_ref()
                        .is_some_and(|bridge| bridge.state().in_match())
                {
                    Err("checkpoint load requires a local campaign session".into())
                } else if let (Some(zone), Some(authority)) =
                    (restart_zone(frame, session), net.authority_world.as_ref())
                {
                    authority
                        .0
                        .prepare_campaign_checkpoint_load()
                        .and_then(|checkpoint| {
                            session
                                .session_swap_request
                                .request_campaign_checkpoint(zone, checkpoint)
                        })
                } else {
                    Err("checkpoint load needs the active campaign host".into())
                };
                match result {
                    Ok(()) => console.echo_line(
                        "checkpoint_load: loading the last committed campaign checkpoint",
                    ),
                    Err(error) => {
                        console.dispatch.release();
                        console.echo_line(format!("checkpoint_load: {error}"));
                    }
                }
            }
            "round_restart" => {
                let result = if !cmd.args.is_empty() {
                    Err("usage: round_restart".into())
                } else if let Some(authority) = net.authority_world.as_mut() {
                    authority.0.request_round_restart()
                } else {
                    Err("round restart needs the match host".into())
                };
                match result {
                    Ok(()) => console.echo_line("round_restart: requested script round restart"),
                    Err(error) => console.echo_line(format!("round_restart: {error}")),
                }
            }
            "map_restart" => {
                let zone = restart_zone(frame, session);
                match (cmd.args.is_empty(), zone) {
                    (false, _) => {
                        console.dispatch.release();
                        console.echo_line("usage: map_restart");
                    }
                    (true, None) => {
                        console.dispatch.release();
                        console.echo_line("map_restart: no map to restart");
                    }
                    (true, Some(zone)) => {
                        let result =
                            if frame.match_runtime_profile.as_ref().is_some_and(|profile| {
                                profile.0 == asset_core::RuntimeProfile::Campaign
                            }) {
                                session
                                    .session_swap_request
                                    .request_campaign_zone(zone.clone())
                            } else {
                                session.session_swap_request.request_zone(zone.clone())
                            };
                        match result {
                            Ok(()) => console.echo_line(format!("map_restart: requested `{zone}`")),
                            Err(error) => {
                                console.dispatch.release();
                                console.echo_line(format!("map_restart: {error}"));
                            }
                        }
                    }
                }
            }
            "map" => match cmd.args.as_slice() {
                [zone] => {
                    let selected = if frame.role.runs_authority() {
                        match frame.launch_identity.as_ref() {
                            Some(identity) => {
                                assets::MergedMap::select_name(&identity.artifacts, zone)
                            }
                            None => Ok(zone.clone()),
                        }
                    } else {
                        Ok(zone.clone())
                    };
                    match selected.and_then(|zone| session.session_swap_request.request_zone(zone))
                    {
                        Ok(()) => console.echo_line(format!("map: requested `{zone}`")),
                        Err(error) => {
                            console.dispatch.release();
                            console.echo_line(format!("map: {error}"));
                        }
                    }
                }
                _ => {
                    console.dispatch.release();
                    console.echo_line("usage: map <zone>");
                }
            },
            "disconnect" => {
                let in_session = can_leave(frame, net, session, replay);
                if !cmd.args.is_empty() {
                    console.dispatch.release();
                    console.echo_line("usage: disconnect");
                } else if !in_session {
                    console.dispatch.release();
                    console.echo_line("disconnect: no session to leave");
                } else {
                    match session.session_swap_request.request_leave() {
                        Ok(()) => {
                            diag::lifecycle_boundary("disconnect_requested", "");
                            console.echo_line("disconnect: waiting for session teardown");
                        }
                        Err(error) => {
                            console.dispatch.release();
                            console.echo_line(format!("disconnect: {error}"));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}
