use std::time::Duration;

#[derive(Default)]
pub(crate) struct ReloadCountdown(Option<(sim::CampaignReloadRequest, Duration)>);

pub fn reload_campaign(
    frame: &frame::FrameState,
    net: &net::NetState,
    session: &mut crate::SessionState,
) {
    let Some(installed) = frame.installed_match.as_ref() else {
        return;
    };
    if frame.role != frame::RuntimeRole::Listen
        || net
            .master_bridge
            .as_ref()
            .is_some_and(|bridge| bridge.state().in_match())
        || session.session_swap_request.is_pending()
    {
        return;
    }
    let Some(authority) = net.authority_world.as_ref() else {
        return;
    };
    let countdown = &mut session.reload_countdown;
    let swap = &mut session.session_swap_request;
    let Some(request) = authority.0.campaign_reload_request() else {
        countdown.0 = None;
        return;
    };
    let now = frame.time_real.elapsed();
    let (started_request, started) = countdown.0.get_or_insert((request, now));
    if *started_request != request {
        *started_request = request;
        *started = now;
    }
    if now.saturating_sub(*started) <= Duration::from_millis(u64::from(request.delay_ms)) {
        return;
    }
    let checkpoint = authority.0.committed_campaign_checkpoint().is_some();
    let result = if checkpoint {
        authority
            .0
            .prepare_campaign_checkpoint_load()
            .and_then(|load| swap.request_campaign_checkpoint(installed.zone.clone(), load))
    } else {
        swap.request_campaign_zone(installed.zone.clone())
    };
    match result {
        Ok(()) => diag::info!(
            Sim,
            "campaign reload: {:?} after {} real ms, checkpoint={checkpoint}",
            request.cause,
            request.delay_ms
        ),
        Err(error) => diag::warn!(Sim, "campaign reload refused: {error}"),
    }
}
