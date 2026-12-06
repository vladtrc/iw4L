use std::io::Write;

use frame::FrameState;
use net::{MasterBridge, MasterBridgeState, NetState};

use crate::ConsoleDomain;

const LEAVE_BUDGET: std::time::Duration = std::time::Duration::from_millis(250);

#[derive(Default)]
pub struct ConsoleTailRuntime {
    enabled: bool,
    exit_processed: bool,
    settings: crate::user_settings::UserSettingsPersistence,
    profile: crate::local_profile::ProfilePersistence,
}

impl ConsoleTailRuntime {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    pub fn initialize(
        &mut self,
        frame: &mut FrameState,
        net: &mut NetState,
        session: &mut ::session::SessionState,
        console: &mut ConsoleDomain,
    ) {
        if !self.enabled {
            return;
        }
        crate::plugin::setup_console(console);
        self.settings.load(frame, console);
        crate::local_input::sync(net, session, console);
        self.profile.load(frame, net, session);
        crate::local_account::load(frame, net, console);
    }

    pub fn save_settings(&mut self, frame: &FrameState, console: &ConsoleDomain) {
        if self.enabled {
            self.settings.save(frame, console);
        }
    }

    pub fn update(
        &mut self,
        frame: &FrameState,
        net: &mut NetState,
        audio: &audio::AudioState,
        session: &mut ::session::SessionState,
        console: &mut ConsoleDomain,
        code: Option<i32>,
    ) -> Option<i32> {
        if !self.enabled {
            return None;
        }
        if code.is_some() && self.exit_processed {
            return code;
        }
        if code.is_some()
            && let Some(bridge) = net.master_bridge.as_ref()
        {
            leave_master(bridge);
        }
        self.profile.save(frame, net, session);
        crate::local_account::save(frame, net, session, console);
        if code.is_some() {
            silence_audio(audio);
            self.exit_processed = true;
        }
        code
    }
}

const AUDIO_FADE: std::time::Duration = std::time::Duration::from_millis(60);

pub fn finish_exit(code: i32) -> ! {
    diag::lifecycle_boundary("process_exit", &format!(" code={code}"));
    diag::flush();
    let _ = std::io::stdout().flush();
    diag::exit::exit_now(code);
}

fn silence_audio(audio: &audio::AudioState) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    runtime.set_master_volume(0.0);
    std::thread::sleep(AUDIO_FADE);
}

fn leave_master(bridge: &MasterBridge) {
    if !matches!(
        bridge.state(),
        MasterBridgeState::Hosting { .. }
            | MasterBridgeState::Joining { .. }
            | MasterBridgeState::Joined { .. }
    ) {
        return;
    }
    bridge.leave();
    let until = std::time::Instant::now() + LEAVE_BUDGET;
    while std::time::Instant::now() < until {
        if bridge.state().is_terminal() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    diag::warn!(
        Console,
        "quit: master had not confirmed the leave after {}ms",
        LEAVE_BUDGET.as_millis()
    );
}
