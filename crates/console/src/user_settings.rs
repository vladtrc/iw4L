use std::{fs, path::PathBuf};

use frame::FrameState;
use frame::input::{InputEvents, InputFrame, KeyCode};
use tracing::warn;

use crate::{BindButton, ConsoleDomain, KeyBinds, binds::wheel_button, display_button};

#[derive(Default)]
pub(crate) struct PendingMenuBinding {
    id: Option<u32>,
    armed: bool,
}

#[derive(Default)]
pub(crate) struct UserSettingsPersistence {
    path: Option<PathBuf>,
    last_payload: Option<String>,
    last_revs: Option<(u64, u64)>,
}

impl UserSettingsPersistence {
    pub(crate) fn load(&mut self, frame: &mut FrameState, console: &mut ConsoleDomain) {
        let path = frame
            .launch_identity
            .as_ref()
            .and_then(|identity| settings_path(&identity.artifacts));
        let Some(path) = path else {
            warn!("no HOME or XDG_CONFIG_HOME; user settings are session-only");
            return;
        };
        let settings = frame.settings.get_mut();
        let binds = console.key_binds.get_mut();
        self.path = Some(path.clone());
        match fs::read_to_string(&path) {
            Ok(source) => {
                parse_settings(&source, settings, binds);
                self.last_payload = Some(source);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                // Do not replace settings we could not read with session defaults.
                self.path = None;
                warn!(
                    "could not read {}: {error}; user settings are session-only, file preserved",
                    path.display()
                );
            }
        }
        settings.sanitize();
        if self.last_payload.is_none() {
            self.last_payload = Some(serialize_settings(settings, binds));
        }
    }

    pub(crate) fn save(&mut self, frame: &FrameState, console: &ConsoleDomain) {
        let revs = (frame.settings.rev(), console.key_binds.rev());
        if self.last_revs.replace(revs) == Some(revs) {
            return;
        }
        let payload = serialize_settings(frame.settings.get(), console.key_binds.get());
        if self.last_payload.as_deref() == Some(payload.as_str()) {
            return;
        }
        let Some(path) = self.path.clone() else {
            return;
        };
        let Some(parent) = path.parent() else { return };
        if let Err(error) = fs::create_dir_all(parent) {
            warn!("could not create {}: {error}", parent.display());
            return;
        }
        let temporary = path.with_extension("cfg.tmp");
        if let Err(error) =
            fs::write(&temporary, payload.as_bytes()).and_then(|()| fs::rename(&temporary, &path))
        {
            warn!("could not atomically save {}: {error}", path.display());
            return;
        }
        self.last_payload = Some(payload);
    }
}

struct MenuBindingInputs<'a> {
    input: &'a InputFrame,
    events: &'a InputEvents,
    pad: Option<&'a frame::controller::Gamepad>,
}

impl MenuBindingInputs<'_> {
    fn take_wheel(&self) -> Option<BindButton> {
        self.events
            .wheel
            .iter()
            .fold(None, |first, event| first.or_else(|| wheel_button(event.y)))
    }

    fn next_button(&self, wheel_direction: Option<BindButton>) -> Option<BindButton> {
        let pad = self.pad;
        let pad_start =
            pad.is_some_and(|pad| pad.just_pressed(frame::controller::GamepadButton::Start));
        let pad_button = pad.and_then(|pad| {
            pad.get_just_pressed()
                .copied()
                .filter_map(crate::PadButton::from_gamepad_button)
                .find(|button| *button != crate::PadButton::Start)
        });
        if let Some(button) = pad_button.filter(|_| !pad_start) {
            return Some(BindButton::Pad(button));
        }
        if self.input.keys.just_pressed(KeyCode::Escape) {
            return Some(BindButton::Key(KeyCode::Escape));
        }
        if pad_start {
            return Some(BindButton::Pad(crate::PadButton::Start));
        }
        self.input
            .keys
            .get_just_pressed()
            .copied()
            .map(BindButton::Key)
            .next()
            .or_else(|| {
                self.input
                    .mouse
                    .get_just_pressed()
                    .copied()
                    .map(BindButton::Mouse)
                    .next()
            })
            .or(wheel_direction)
    }
}

pub(crate) fn consume_menu_binding(
    frame: &mut FrameState,
    ui: &mut ui::UiState,
    console: &mut ConsoleDomain,
) {
    let pending = &mut console.pending_menu_binding;
    let view = &mut ui.binding_view;
    let capture = &mut frame.ui_binding_capture;
    capture.consumed_input = false;
    if capture.command.is_none() {
        pending.id = None;
        view.listening = None;
    }
    let input = MenuBindingInputs {
        input: &frame.input_frame,
        events: &frame.input_events,
        pad: frame.active_pad.0.and_then(|id| frame.gamepads.get(id)),
    };
    let wheel_direction = input.take_wheel();
    let mut began = false;
    for intent in frame.ui_bind_requests.drain(..) {
        if let Some(id) = input_iw4::command_id_lookup(&intent.command) {
            capture.command = Some(intent.command.clone());
            pending.id = Some(id);
            view.listening = Some(id);
            view.revision = view.revision.wrapping_add(1);
            pending.armed = false;
            began = true;
        } else {
            capture.command = None;
            pending.id = None;
            view.listening = None;
        }
    }
    let Some(id) = pending.id else { return };
    if began || !pending.armed {
        pending.armed = true;
        return;
    }
    let button = input.next_button(wheel_direction);
    if let Some(BindButton::Pad(button)) = button
        && button != crate::PadButton::Start
    {
        capture.command = None;
        capture.consumed_input = true;
        let binds = console.key_binds.get_mut();
        binds.clear_command_on(id, true);
        binds.set(BindButton::Pad(button), id);
        if frame.settings.pad_layout != frame::GameSettings::PAD_LAYOUT_CUSTOM {
            frame.settings.get_mut().pad_layout = frame::GameSettings::PAD_LAYOUT_CUSTOM;
        }
        pending.id = None;
        pending.armed = false;
        view.listening = None;
        view.revision = view.revision.wrapping_add(1);
        return;
    }
    if matches!(
        button,
        Some(BindButton::Key(KeyCode::Escape) | BindButton::Pad(crate::PadButton::Start))
    ) {
        capture.command = None;
        capture.consumed_input = true;
        pending.id = None;
        pending.armed = false;
        view.listening = None;
        view.revision = view.revision.wrapping_add(1);
        return;
    }
    let Some(button) = button else { return };
    capture.command = None;
    capture.consumed_input = true;
    let binds = console.key_binds.get_mut();
    binds.clear_command_on(id, false);
    binds.set(button, id);
    pending.id = None;
    pending.armed = false;
    view.listening = None;
    view.revision = view.revision.wrapping_add(1);
}

pub(crate) fn sync_binding_view(
    frame: &mut FrameState,
    ui: &mut ui::UiState,
    console: &mut ConsoleDomain,
) {
    let rev = console.key_binds.rev();
    if console.last_binding_view_binds_rev == Some(rev) {
        return;
    }
    console.last_binding_view_binds_rev = Some(rev);
    let binds = console.key_binds.get();
    let view = &mut ui.binding_view;
    let dvars = &mut frame.ui_menu_dvars;
    let mut chords = std::collections::BTreeMap::<u32, (Vec<String>, Vec<String>)>::new();
    for (button, id) in binds.iter() {
        let (keys, buttons) = chords.entry(id).or_default();
        match button {
            BindButton::Pad(pad) => buttons.push(pad.icon_prompt().to_owned()),
            _ => keys.push(display_button(button)),
        }
    }
    view.chords.clear();
    for (id, (mut keys, mut buttons)) in chords {
        keys.sort();
        keys.dedup();
        buttons.sort();
        buttons.dedup();
        let text = match (keys.is_empty(), buttons.is_empty()) {
            (false, false) => format!("{} | {}", keys.join(" OR "), buttons.join(" OR ")),
            (false, true) => keys.join(" OR "),
            (true, false) => buttons.join(" OR "),
            (true, true) => continue,
        };
        view.chords.insert(id, text);
    }
    // Publish every command so removing its last binding clears the old label.
    for (id, command) in input_iw4::INPUT_COMMAND_NAMES.iter().enumerate().skip(1) {
        dvars.set(&format!("ui_bind_{command}"), view.chord(id as u32));
    }
    view.revision = view.revision.wrapping_add(1);
}

pub(crate) fn apply_master_volume(
    frame: &FrameState,
    audio: &audio::AudioState,
    console: &mut ConsoleDomain,
) {
    let rev = frame.settings.rev();
    if console.last_volume_settings_rev == Some(rev) {
        return;
    }
    console.last_volume_settings_rev = Some(rev);
    if let Some(audio) = audio.runtime.as_ref() {
        audio.set_master_volume(frame.settings.master_volume);
    }
}

#[derive(Default)]
pub(crate) struct SentPlayerName(Option<(sim::ClientId, [u8; 16])>);

pub(crate) fn sync_player_name(
    frame: &FrameState,
    net: &mut net::NetState,
    sent: &mut SentPlayerName,
) {
    if frame.role == frame::RuntimeRole::Replay {
        sent.0 = None;
        return;
    }
    let local = net.local_present_client.0;
    if let Some(link) = net.udp_client_link.as_ref()
        && (link.connection.is_none()
            || link.assigned_client != Some(local)
            || !link.has_entered_match())
    {
        sent.0 = None;
        return;
    }
    let name = entity_iw4::pack_client_state_name(&frame.settings.player_name);
    let next = (local, name);
    if sent.0.as_ref() == Some(&next) {
        return;
    }
    if let Err(error) = net
        .action_inbox
        .push(local, sim::ClientAction::SetName { name })
    {
        diag::warn!(Console, "name: not queued — {error}");
    } else {
        sent.0 = Some(next);
    }
}

pub(crate) fn settings_path(artifacts: &std::path::Path) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("IW4L_SETTINGS_PATH") {
        return Some(PathBuf::from(path));
    }
    if cfg!(windows) {
        return Some(artifacts.join("settings.cfg"));
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|path| PathBuf::from(path).join(".config")))
        .map(|path| path.join("iw4l/settings.cfg"))
}

pub(crate) fn apply_pad_layout_setting(frame: &FrameState, console: &mut ConsoleDomain) {
    let layout = frame.settings.pad_layout;
    let previous = console.pad_layout_seen.replace(layout);
    if previous.is_none()
        || previous == Some(layout)
        || layout == frame::GameSettings::PAD_LAYOUT_CUSTOM
    {
        return;
    }
    console
        .key_binds
        .get_mut()
        .apply_pad_layout(usize::from(layout));
}

fn parse_into<T: std::str::FromStr>(value: &str, slot: &mut T) {
    if let Ok(value) = value.parse() {
        *slot = value;
    }
}

fn serialize_settings(settings: &frame::GameSettings, binds: &KeyBinds) -> String {
    let safe_name = settings.player_name.replace(['\n', '\r', '='], " ");
    let mut lines = vec![
        "// IW4L user settings v3".to_owned(),
        format!(
            "resolution={}x{}",
            settings.resolution.width, settings.resolution.height
        ),
        format!("fullscreen={}", settings.fullscreen),
        format!("vsync={}", settings.vsync),
        format!("master_volume={:.3}", settings.master_volume),
        format!("brightness={:.3}", settings.brightness),
        format!("fov={:.0}", settings.fov),
        format!("third_person={}", settings.third_person),
        format!("shadows={}", settings.shadows),
        format!("depth_of_field={}", settings.depth_of_field),
        format!("bloom={}", settings.bloom),
        format!("sensitivity={:.3}", settings.sensitivity),
        format!("invert_mouse={}", settings.invert_mouse),
        format!("player_name={safe_name}"),
        format!("pad_layout={}", settings.pad_layout),
        format!("pad_stick_layout={}", settings.pad_stick_layout),
        format!("pad_sensitivity_preset={}", settings.pad_sensitivity_preset),
        format!(
            "pad_custom_sensitivity={:.3}",
            settings.pad_custom_sensitivity
        ),
        format!("pad_ads_sensitivity={:.2}", settings.pad_ads_sensitivity),
        format!("pad_invert={}", settings.pad_invert),
        format!("pad_curve={}", settings.pad_curve),
        format!("pad_acceleration={}", settings.pad_acceleration),
        format!("pad_aim_assist={}", settings.pad_aim_assist),
        format!("pad_prompts={}", settings.pad_prompts),
        format!("pad_vibration={}", settings.pad_vibration),
        format!("pad_deadzone_left={:.2}", settings.pad_deadzone_left),
        format!("pad_deadzone_right={:.2}", settings.pad_deadzone_right),
    ];
    lines.extend(crate::game_folders::serialize_game_folders(settings));
    lines.push("unbindall".to_owned());
    lines.extend(binds.list_lines());
    lines.push(String::new());
    lines.join("\n")
}

fn parse_settings(source: &str, settings: &mut frame::GameSettings, binds: &mut KeyBinds) {
    let mut bind_script = String::new();
    for raw in source.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("bind ") || line == "unbindall" {
            bind_script.push_str(line);
            bind_script.push('\n');
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            warn!("ignored malformed setting line: {line}");
            continue;
        };
        match key {
            "resolution" => {
                if let Some((w, h)) = value.split_once('x')
                    && let (Ok(width), Ok(height)) = (w.parse(), h.parse())
                {
                    settings.resolution = frame::DisplayResolution::new(width, height);
                }
            }
            "fullscreen" => {
                if let Ok(value) = value.parse() {
                    settings.fullscreen = value;
                }
            }
            "vsync" => {
                if let Ok(value) = value.parse() {
                    settings.vsync = value;
                }
            }
            "third_person" => parse_into(value, &mut settings.third_person),
            "fov" => {
                if let Ok(v) = value.parse() {
                    settings.fov = v;
                }
            }
            "brightness" => {
                if let Ok(v) = value.parse() {
                    settings.brightness = v;
                }
            }
            "shadows" => {
                if let Ok(v) = value.parse() {
                    settings.shadows = v;
                }
            }
            "depth_of_field" => {
                if let Ok(v) = value.parse() {
                    settings.depth_of_field = v;
                }
            }
            "bloom" => {
                if let Ok(v) = value.parse() {
                    settings.bloom = v;
                }
            }
            "master_volume" => {
                if let Ok(value) = value.parse() {
                    settings.master_volume = value;
                }
            }
            "sensitivity" => {
                if let Ok(value) = value.parse() {
                    settings.sensitivity = value;
                }
            }
            "invert_mouse" => {
                if let Ok(value) = value.parse() {
                    settings.invert_mouse = value;
                }
            }
            "player_name" => settings.player_name = value.to_owned(),
            "pad_layout" => parse_into(value, &mut settings.pad_layout),
            "pad_stick_layout" => parse_into(value, &mut settings.pad_stick_layout),
            "pad_sensitivity" => {
                if let Ok(old) = value.parse::<f32>() {
                    settings.pad_custom_sensitivity = old.clamp(1.0, 10.0) / 3.0;
                    settings.pad_sensitivity_preset = 0;
                }
            }
            "pad_sensitivity_preset" => parse_into(value, &mut settings.pad_sensitivity_preset),
            "pad_custom_sensitivity" => parse_into(value, &mut settings.pad_custom_sensitivity),
            "pad_ads_sensitivity" => parse_into(value, &mut settings.pad_ads_sensitivity),
            "pad_invert" => parse_into(value, &mut settings.pad_invert),
            "pad_curve" => parse_into(value, &mut settings.pad_curve),
            "pad_acceleration" => parse_into(value, &mut settings.pad_acceleration),
            "pad_aim_assist" => parse_into(value, &mut settings.pad_aim_assist),
            "pad_prompts" => parse_into(value, &mut settings.pad_prompts),
            "pad_vibration" => parse_into(value, &mut settings.pad_vibration),
            "pad_deadzone_left" => parse_into(value, &mut settings.pad_deadzone_left),
            "pad_deadzone_right" => parse_into(value, &mut settings.pad_deadzone_right),
            _ if crate::game_folders::parse_game_folder(key, value, settings) => {}
            _ => warn!("ignored unknown setting `{key}`"),
        }
    }
    if !bind_script.is_empty() {
        let warnings = binds.apply_config_script(&bind_script);
        for warning in warnings {
            warn!("settings bind: {warning}");
        }
    }
    if !source
        .lines()
        .any(|line| line.trim() == "// IW4L user settings v3")
    {
        for (key, command) in [
            (KeyCode::KeyT, "chatmodepublic"),
            (KeyCode::KeyY, "chatmodeteam"),
        ] {
            if let Some(id) = input_iw4::command_id_lookup(command)
                && binds.get(BindButton::Key(key)).is_none()
                && !binds.iter().any(|(_, bound)| bound == id)
            {
                binds.set(BindButton::Key(key), id);
            }
        }
    }
    if !binds.has_pad_binds() {
        binds.apply_pad_layout(usize::from(settings.pad_layout.min(4)));
    }
    if source
        .lines()
        .next()
        .is_some_and(|line| line.trim() == "// IW4L user settings v1")
        && binds.get(BindButton::Key(KeyCode::Digit4)).is_none()
        && !binds.iter().any(|(_, id)| id == 21)
    {
        binds.set(BindButton::Key(KeyCode::Digit4), 21);
    }
}

pub(crate) fn native_menu_settings(
    commands: &[crate::ConsoleCommand],
    frame: &mut FrameState,
    scene: &mut render_frontend::scene::RenderSceneState,
    frontend: &mut render_frontend::RenderFrontendState,
    console: &mut ConsoleDomain,
) {
    for command in commands {
        if !matches!(command.name.as_str(), "set" | "seta") {
            continue;
        }
        let [name, value, ..] = command.args.as_slice() else {
            continue;
        };
        let settings = frame.settings.get_mut();
        match name.as_str() {
            "ui_r_mode" => {
                if let Some((w, h)) = value.split_once('x')
                    && let (Ok(w), Ok(h)) = (w.parse(), h.parse())
                {
                    settings.resolution = frame::DisplayResolution::new(w, h);
                }
            }
            "ui_r_displayMode" => settings.fullscreen = value == "1",
            "ui_r_vsync" => settings.vsync = value == "1",
            "ui_volume" => {
                if let Ok(v) = value.parse::<f32>()
                    && v.is_finite()
                {
                    settings.master_volume = v;
                }
            }
            "ui_player_name" => settings.player_name = value.clone(),
            "ui_sensitivity" => {
                if let Ok(v) = value.parse::<f32>()
                    && v.is_finite()
                {
                    settings.sensitivity = v;
                }
            }
            "ui_fov" => {
                if let Ok(v) = value.parse::<f32>() {
                    settings.fov = v;
                }
            }
            "ui_brightness" => {
                if let Ok(v) = value.parse::<f32>()
                    && v.is_finite()
                {
                    settings.brightness = v;
                }
            }
            "ui_third_person" | "cg_thirdPerson" => settings.third_person = value == "1",
            "ui_shadows" => settings.shadows = value == "1",
            "ui_dof" => settings.depth_of_field = value == "1",
            "ui_bloom" => settings.bloom = value == "1",
            "ui_pad_layout" => parse_into(value, &mut settings.pad_layout),
            "ui_pad_stick_layout" => parse_into(value, &mut settings.pad_stick_layout),
            "ui_pad_sensitivity_preset" => parse_into(value, &mut settings.pad_sensitivity_preset),
            "ui_pad_custom_sensitivity" => {
                parse_into(value, &mut settings.pad_custom_sensitivity);
                settings.pad_sensitivity_preset = 0;
            }
            "ui_pad_ads_sensitivity" => parse_into(value, &mut settings.pad_ads_sensitivity),
            "ui_pad_invert" => settings.pad_invert = value == "1",
            "ui_pad_curve" => parse_into(value, &mut settings.pad_curve),
            "ui_pad_acceleration" => settings.pad_acceleration = value == "1",
            "ui_pad_aim_assist" => parse_into(value, &mut settings.pad_aim_assist),
            "ui_pad_prompts" => parse_into(value, &mut settings.pad_prompts),
            "ui_pad_test_rumble" => {
                if value == "1" {
                    frame
                        .test_controller_rumble
                        .push(frame::TestControllerRumble);
                }
            }
            "ui_pad_vibration" => settings.pad_vibration = value == "1",
            "ui_pad_deadzone_left" => parse_into(value, &mut settings.pad_deadzone_left),
            "ui_pad_deadzone_right" => parse_into(value, &mut settings.pad_deadzone_right),
            _ => continue,
        }
        settings.sanitize();
    }
    let rev = frame.settings.rev();
    if console.last_menu_settings_rev != Some(rev) {
        console.last_menu_settings_rev = Some(rev);
        let settings = frame.settings.get();
        scene.sm_enable.enabled = Some(settings.shadows);
        frontend.dof_dvars.enable = settings.depth_of_field;
        frontend.glow_dvars.enable = settings.bloom;
    }
    let settings = frame.settings.get();
    let dvars = &mut frame.ui_menu_dvars;
    dvars.set("ui_volume", settings.master_volume.to_string());
    dvars.set("ui_brightness", settings.brightness.to_string());
    dvars.set("ui_fov", settings.fov.to_string());
    dvars.set("ui_sensitivity", settings.sensitivity.to_string());
    for name in ["ui_third_person", "cg_thirdPerson"] {
        dvars.set(name, if settings.third_person { "1" } else { "0" });
    }
    dvars.set("ui_player_name", settings.player_name.clone());
    dvars.set("ui_shadows", if settings.shadows { "1" } else { "0" });
    dvars.set("ui_dof", if settings.depth_of_field { "1" } else { "0" });
    dvars.set("ui_bloom", if settings.bloom { "1" } else { "0" });
    dvars.set("ui_r_mode", settings.resolution.to_string());
    dvars.set(
        "ui_r_displayMode",
        if settings.fullscreen { "1" } else { "0" },
    );
    dvars.set("ui_r_vsync", if settings.vsync { "1" } else { "0" });
    dvars.set("ui_pad_layout", settings.pad_layout.to_string());
    dvars.set("ui_pad_stick_layout", settings.pad_stick_layout.to_string());
    dvars.set(
        "ui_pad_sensitivity_preset",
        settings.pad_sensitivity_preset.to_string(),
    );
    dvars.set(
        "ui_pad_custom_sensitivity",
        settings.pad_custom_sensitivity.to_string(),
    );
    dvars.set(
        "ui_pad_ads_sensitivity",
        settings.pad_ads_sensitivity.to_string(),
    );
    dvars.set("ui_pad_invert", if settings.pad_invert { "1" } else { "0" });
    dvars.set("ui_pad_curve", settings.pad_curve.to_string());
    dvars.set(
        "ui_pad_acceleration",
        if settings.pad_acceleration { "1" } else { "0" },
    );
    dvars.set("ui_pad_aim_assist", settings.pad_aim_assist.to_string());
    dvars.set("ui_pad_prompts", settings.pad_prompts.to_string());
    dvars.set(
        "ui_pad_vibration",
        if settings.pad_vibration { "1" } else { "0" },
    );
    dvars.set(
        "ui_pad_deadzone_left",
        settings.pad_deadzone_left.to_string(),
    );
    dvars.set(
        "ui_pad_deadzone_right",
        settings.pad_deadzone_right.to_string(),
    );
}
