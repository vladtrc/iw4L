use std::io::Write;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use net::{MasterBridge, MasterBridgeState};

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

    pub fn initialize(&mut self, world: &mut World) {
        if !self.enabled {
            return;
        }
        crate::plugin::setup_console(world);
        self.settings.load(world);
        world
            .run_system_cached(crate::local_input::sync)
            .expect("initialize input bindings");
        self.profile.load(world);
        world
            .run_system_cached(crate::local_account::load)
            .expect("load local account");
    }

    pub fn save_settings(&mut self, world: &mut World) {
        if self.enabled {
            self.settings.save(world);
        }
    }

    pub fn update(&mut self, world: &mut World, code: Option<i32>) -> Option<i32> {
        if !self.enabled {
            return None;
        }
        if code.is_some() && self.exit_processed {
            return code;
        }
        if code.is_some() {
            if let Some(bridge) = world.get_resource::<MasterBridge>() {
                leave_master(bridge);
            }
        }
        self.profile.save(world);
        world
            .run_system_cached(crate::local_account::save)
            .expect("save local account");
        if code.is_some() {
            silence_audio(world);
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

fn silence_audio(world: &mut World) {
    let Some(audio) = world.get_resource::<audio::AudioRuntime>() else {
        return;
    };
    audio.set_master_volume(0.0);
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
