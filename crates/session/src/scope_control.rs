use crate::state::StagedMatchInstall;
use frame::{FrameState, MatchScope};

pub type ScopeControl = frame::ScopeRequests<Box<StagedMatchInstall>>;

pub(crate) fn accepts_install(
    session: &crate::SessionState,
    net: &net::NetState,
    key: frame::MatchKey,
) -> bool {
    session.session_swap_request.can_install()
        && (key.is_none()
            || net.master_bridge.as_ref().is_some_and(|bridge| {
                let state = bridge.state();
                state.in_match() && state.identity().match_key() == key
            }))
}

pub fn resolve_scope(
    frame: &mut FrameState,
    net: &net::NetState,
    audio: &mut audio::AudioState,
    fx: &mut render_frontend::presentation_fx::RenderFxState,
    frontend: &mut render_frontend::RenderFrontendState,
    session: &mut crate::SessionState,
) {
    let decision = session.scope_control.take_decision();
    if let Some(target) = decision.target {
        if target == MatchScope::Absent {
            if let Some(pending) = session.load_runtime.unresolved.take() {
                pending.progress.cancel();
                frame.retiring.hand_over(pending);
            }
            if let Some(request) = session.load_runtime.request.take() {
                request.progress.cancel();
                frame.retiring.hand_over(request);
            }
            frame.map_load_approved.clear();
            frame.map_load_failed.clear();
        }
        if target != MatchScope::Live {
            if let Some(install) = session.scope_control.take_install() {
                frame.retiring.hand_over(install);
            }
            session.discard_staging(&mut frame.retiring);
            frame.discard_staging();
            audio.discard_staging(&mut frame.retiring);
            fx.discard_staging(&mut frame.retiring);
            frontend.discard_staging(&mut frame.retiring);
        }
        if target == MatchScope::Live {
            if let Some((key, mut install)) = session.scope_control.take_install() {
                if !accepts_install(session, net, key) {
                    frame.retiring.hand_over(install);
                    return;
                }
                if frame.role.runs_client()
                    && !audio.silent
                    && audio.prepared_match_audio_key() != Some(key)
                {
                    frame.map_load_failed.push(frame::MapLoadFailed {
                        match_key: key,
                        zone: String::new(),
                        error: "Prepared audio does not belong to the current load".into(),
                    });
                    frame.retiring.hand_over(install);
                    return;
                }
                audio.stage_prepared_match_audio();
                if let Some(products) = install.world_products.take() {
                    frame.staged_world_products = Some(products);
                }
                if let Some(scene) = install.world_scene.take() {
                    frontend.stage_world_scene(scene);
                }
                if let (Some(catalog), Some(models), Some(impact), Some(tracers)) = (
                    install.fx_catalog.take(),
                    install.fx_models.take(),
                    install.impact_fx.take(),
                    install.tracers.take(),
                ) {
                    fx.stage_match_assets(catalog, models, impact, tracers);
                }
                session.pending_install = Some((key, install));
            } else {
                return;
            }
        }
        frame.lifecycle_requests.request_scope(target);
    }
    if let Some(round) = decision.round
        && frame.lifecycle.round.is_some()
    {
        frame.lifecycle_requests.request_round(round);
    }
}

#[derive(Default)]
pub(crate) struct RoundClock(Option<(u32, bool)>);

pub(crate) fn follow_round(net: &net::NetState, session: &mut crate::SessionState) {
    let Some(snapshot) = net.last_adopted.next() else {
        return;
    };
    let playing = snapshot.meta.phase == sim::MatchPhase::Playing;
    let next = (snapshot.meta.round_serial, playing);
    if session.round_clock.0 == Some(next) {
        return;
    }
    if playing {
        session.scope_control.begin_round();
    } else {
        session.scope_control.end_round();
    }
    session.round_clock.0 = Some(next);
}
