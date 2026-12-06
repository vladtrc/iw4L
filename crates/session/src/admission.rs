use frame::{AppScreen, RuntimeRole};
use net::SignonPhase;

pub fn update_admission(
    frame: &frame::FrameState,
    net: &mut net::NetState,
    audio: &audio::AudioState,
    frontend: &render_frontend::RenderFrontendState,
    session: &mut crate::SessionState,
) {
    let role = frame.role;
    if let (Some(live), Some(installed)) = (
        session.live_world_identity.as_mut(),
        net.client_admission.core.installed(),
    ) && live.match_key.is_none()
        && !installed.is_none()
    {
        if let Some(authority) = net.authority_world.as_mut() {
            authority
                .0
                .world_objects_mut()
                .set_map_round_epoch(installed.match_epoch);
        }
        live.match_key = installed;
    }
    let installed = frame.in_match()
        && session
            .live_world_identity
            .as_ref()
            .is_some_and(|live| net.client_admission.core.installed() == Some(live.match_key));
    let mut decision = crate::readiness::decide_readiness(
        role,
        frame.headless,
        installed,
        Some(frame.bot_navigation_ready.0),
        frontend.world_scene.as_ref().map(|scene| scene.readiness),
        Some(audio.ready.0),
    );
    if frame.load_cinematic_playing {
        decision.advancement = false;
    }
    net.authority_load_hold.0 = !decision.advancement;
    if let Some(live) = session.live_world_identity.as_ref() {
        net.client_admission
            .core
            .apply_presentation(live.match_key, decision.presentation);
        net.client_admission
            .core
            .apply_local_authority_ready(live.match_key, decision.advancement);
        if let Some(failure) = decision.failure {
            let failure = net::SessionFail {
                stage: net::FailStage::Load,
                source: failure.source().to_owned(),
                match_key: live.match_key,
            };
            net.client_admission.core.apply_fail(failure.clone());
            net.signon.phase = SignonPhase::Failed(net::SignonFailReason::Transport {
                source: failure.source,
                stage: failure.stage,
                match_key: failure.match_key,
            });
        }
    }
    let admitted = installed
        && !frame.load_cinematic_playing
        && decision.presentation
        && !net.signon.phase.is_failed()
        && match role {
            RuntimeRole::Client => net.client_admission.core.class_select_allowed(),
            RuntimeRole::Listen | RuntimeRole::Dedicated => {
                net.client_admission.core.local_class_select_allowed()
            }
            RuntimeRole::Replay => !net.signon.phase.is_failed(),
        };
    session.readiness_policy = crate::SessionReadinessPolicy {
        advancement_allowed: decision.advancement,
        presentation_allowed: decision.presentation,
        admission_allowed: admitted,
        input_allowed: admitted && matches!(role, RuntimeRole::Listen | RuntimeRole::Client),
    };
    let presentation_ready = decision.presentation;
    let audio_ready = audio.ready.0.is_ready();
    if net.signon.admitted != admitted {
        net.signon.admitted = admitted;
        diag::info!(
            Sim,
            "admission admitted={admitted} role={role:?} phase={:?} presentation={presentation_ready} audio={audio_ready}",
            net.signon.phase
        );
    }
}

pub fn drive_class_select_screen(
    frame: &mut frame::FrameState,
    net: &net::NetState,
    session: &mut crate::SessionState,
) {
    let world_installed = frame.in_match();
    let admitted = net.signon.may_select_class();
    if net.signon.phase.is_failed() {
        if let Some(loading) = session.loading_screen.as_mut()
            && let SignonPhase::Failed(reason) = &net.signon.phase
            && loading.failure().is_none()
        {
            loading.fail(reason.to_string());
        }
        if let Some(load) = session.load_runtime.process.as_mut() {
            load.fail();
        }
        if matches!(frame.screen, AppScreen::ClassSelect | AppScreen::InGame) {
            frame.screen = AppScreen::MainMenu;
        }
        return;
    }
    if !admitted || !world_installed {
        // Local preparation can be finished long before the session says this
        // client may continue. That wait is the load's own row, so the table
        // can say what is holding it rather than showing everything green.
        if world_installed
            && let Some(load) = session.load_runtime.process.as_mut()
        {
            load.await_admission();
        }
        return;
    }
    // The load ends here, with or without a screen over it.
    if let Some(load) = session.load_runtime.process.as_mut() {
        load.finish();
    }
    // The overlay comes down on its own terms, the class-select hop on the
    // screen's. A replay is already `InGame` by the time this runs — the first
    // presented snapshot arms it in `ClientSet::Present`, one set ahead of here —
    // and gating the overlay on the screen too left it up for the whole demo,
    // hiding the world behind `UiLayer::Loading` and holding back map ambience.
    if let Some(loading) = session.loading_screen.as_mut() {
        loading.finish();
    }
    if matches!(frame.screen, AppScreen::Loading | AppScreen::MainMenu) {
        frame.screen = AppScreen::ClassSelect;
    }
}
