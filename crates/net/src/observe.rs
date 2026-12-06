use crate::NetState;
use sim::ClientLifecycle;

type FeelFields<'a> = (
    i32,
    Option<i32>,
    Option<i32>,
    Option<&'a str>,
    Option<i32>,
    Option<[f32; 3]>,
    Option<[f32; 3]>,
    Option<f32>,
    Option<i64>,
    Option<i32>,
    Option<i32>,
);

pub(crate) fn latch_ingress_queue(net: &mut NetState) {
    net.ingress_queue_census = Some(net.cmd_inbox.unique_queue_depth(net.local_present_client.0) as i64);
}

pub(crate) fn emit_feel(net: &NetState, runs_client: bool) {
    if !perf::enabled() || !runs_client {
        return;
    }
    let local_id = net.local_present_client.0;
    let auth_ps = net
        .authority_world
        .as_ref()
        .and_then(|w| w.0.player(local_id));
    let adopted_ps = net.last_adopted.next().and_then(|snap| {
        snap.players
            .iter()
            .find(|(id, _)| *id == local_id)
            .map(|(_, ps)| ps)
    });
    let pred_ps = net.client_prediction.0.predicted_local();
    let lifecycle = net
        .presented
        .snapshot()
        .and_then(|s| s.meta.for_client(local_id))
        .map(|m| lifecycle_label(m.lifecycle));
    perf::instant!("feel", "iw4l.sim", |ctx| {
        let (
            time_ms,
            fanout_seat_applied,
            seat_lookup_tick,
            present_choice,
            present_snapshot_delta_time,
            authority_origin,
            adopted_origin,
            client_clock_debt_ms,
            ingress_queue_depth,
            authority_command_time,
            predicted_command_time,
        ): FeelFields<'_> = (
            net.frame_clock.time(),
            net.listen_fanout_census.seat_applied,
            net.listen_fanout_census.seat_lookup_tick,
            net.present_local_census.choice,
            net.present_local_census.snapshot_delta_time,
            auth_ps.map(|p| p.origin),
            adopted_ps.map(|p| p.origin),
            Some(net.client_clock.debt_ms()),
            net.ingress_queue_census,
            auth_ps.map(|p| p.command_time),
            pred_ps.map(|p| p.command_time),
        );
        ctx.arg("time_ms", i64::from(time_ms));
        ctx.arg("lifecycle", lifecycle);
        ctx.arg("fanout_seat_applied", fanout_seat_applied.map(i64::from));
        ctx.arg("seat_lookup_tick", seat_lookup_tick.map(i64::from));
        ctx.arg("present_choice", present_choice);
        ctx.arg(
            "present_snapshot_delta_time",
            present_snapshot_delta_time.map(i64::from),
        );
        if let Some(o) = authority_origin {
            ctx.arg("authority_origin_x", f64::from(o[0]));
            ctx.arg("authority_origin_y", f64::from(o[1]));
            ctx.arg("authority_origin_z", f64::from(o[2]));
        }
        if let Some(o) = adopted_origin {
            ctx.arg("adopted_origin_x", f64::from(o[0]));
            ctx.arg("adopted_origin_y", f64::from(o[1]));
            ctx.arg("adopted_origin_z", f64::from(o[2]));
        }
        ctx.arg("client_clock_debt_ms", client_clock_debt_ms.map(f64::from));
        ctx.arg("ingress_queue_depth", ingress_queue_depth);
        ctx.arg(
            "authority_command_time",
            authority_command_time.map(i64::from),
        );
        ctx.arg(
            "predicted_command_time",
            predicted_command_time.map(i64::from),
        );
    });
}

pub(crate) fn emit_remote(net: &NetState, runs_client: bool) {
    if !perf::enabled() || !runs_client {
        return;
    }
    let local_id = net.local_present_client.0;
    for entry in net.centity_slots.iter_entries() {
        let identity = &entry.identity;
        let runtime = &entry.runtime;
        let Some(client) = identity.client() else {
            continue;
        };
        if client == local_id {
            continue;
        }
        let outcome = net
            .presented
            .remote_sample_provenance(client)
            .map(|p| p.outcome.dump_kind());
        let snap_origin = net
            .last_adopted
            .next()
            .or_else(|| net.presented.snapshot())
            .and_then(|snap| {
                snap.players
                    .iter()
                    .find(|(id, _)| *id == client)
                    .map(|(_, ps)| ps.origin)
            });
        perf::instant!("remote", "iw4l.render", |ctx| {
            let (client, time_ms, pose_e_type, origin, proxy_outcome): (
                u32,
                i32,
                i32,
                [f32; 3],
                Option<&str>,
            ) = (
                client.0,
                net.frame_clock.time(),
                i32::from(runtime.pose_e_type),
                runtime.origin,
                outcome,
            );
            ctx.arg("client", i64::from(client));
            ctx.arg("time_ms", i64::from(time_ms));
            ctx.arg("pose_e_type", i64::from(pose_e_type));
            ctx.arg("origin_x", f64::from(origin[0]));
            ctx.arg("origin_y", f64::from(origin[1]));
            ctx.arg("origin_z", f64::from(origin[2]));
            if let Some(o) = snap_origin {
                ctx.arg("snap_origin_x", f64::from(o[0]));
                ctx.arg("snap_origin_y", f64::from(o[1]));
                ctx.arg("snap_origin_z", f64::from(o[2]));
            }
            ctx.arg("proxy_outcome", proxy_outcome);
        });
    }
}

pub(crate) fn lifecycle_label(life: ClientLifecycle) -> &'static str {
    match life {
        ClientLifecycle::Connecting => "Connecting",
        ClientLifecycle::ChoosingClass => "ChoosingClass",
        ClientLifecycle::SpawnPending => "SpawnPending",
        ClientLifecycle::Alive => "Alive",
        ClientLifecycle::Dead => "Dead",
        ClientLifecycle::RespawnPending => "RespawnPending",
        ClientLifecycle::Spectating => "Spectating",
        ClientLifecycle::Intermission => "Intermission",
    }
}
