use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use glam::prelude::*;
use frame::clock::prelude::*;
use frame::AppScreen;
use frame::ScopeApp;
use frame::controller::{GamepadButton, GamepadEvent, Gamepads, PadId};
use frame::input::{
    ButtonState, InputFrame, Key, KeyCode, KeyboardInput, MouseButton, MouseButtonInput,
    MouseMotion, MouseWheel, NamedKey, BeforeNativeInput,
};
use frame::window::{CursorEntered, CursorGrabMode, WindowFocused};
use frame::window::{Window, WindowRuntime};
use gpu_core::colour::Rgba;
use input_iw4::{SCRIPT_KEYNUM, command_names, input_cmd, key_event, key_up_command_id};
use net::{ClientActionInput, ClientSet, PresentedSnapshot, frame_time_msec, key_frame_msec};
use render_frontend::prepare::scene::world::WorldScene;

use crate::{
    BINDABLE_KEYS, BindButton, ConsoleCommand, ConsoleEditor, ConsoleInputState, KeyBinds,
    binds::{BindInputs, host_keynum, pulse_wheel_binding, wheel_detents},
    is_bind_command,
    registry::ConsoleRegistry,
    suggest::{SuggestTone, suggestion_spans},
};

mod clipboard;
mod dispatch_state;
use clipboard::NativeClipboard;
mod state;

pub use dispatch_state::{ConsoleCommandQueue, ConsoleDispatch, Hold, WaitKind, WaitMovePose};
use dispatch_state::{WAIT_TIMEOUT_SECS, parse_wait_args};
pub use state::{ConsoleSettings, ConsoleState};

const PROMPT: &str = "> ";
const FONT_SIZE: f32 = 15.0;
const COLOR_BODY: Rgba = Rgba::srgb(0.82, 0.92, 0.82);

const COLOR_MATCHED: Rgba = Rgba::srgb(0.40, 0.48, 0.42);

const COLOR_REST_SELECTED: Rgba = Rgba::srgb(0.95, 0.78, 0.35);

const COLOR_REST_MUTED: Rgba = Rgba::srgb(0.48, 0.58, 0.50);
const COLOR_PANEL: Rgba = Rgba::srgba(0.02, 0.03, 0.04, 0.96);

const COLOR_SUGGEST_BG: Rgba = Rgba::srgb(0.02, 0.03, 0.04);

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConsoleDispatchSet;

fn set_editor_line(editor: &mut ConsoleEditor, line: &str) {
    editor.anchor = None;
    editor.line = line.to_owned();
    editor.caret = line.chars().count();
    editor.selected = 0;
}

pub struct ConsolePlugin;

impl Plugin for ConsolePlugin {
    fn build(&self, app: &mut App) {
        app.scoped::<crate::weapon_dispatch::WeaponCompletionState>(frame::MatchScope::Live)
            .scoped::<crate::user_settings::SentPlayerName>(frame::MatchScope::Live)
            .scoped::<crate::barracks_menu::SentPlayerProfile>(frame::MatchScope::Live);

        crate::startup::install_stdin(app);
        crate::chat::install(app);
        app.init_resource::<ConsoleSettings>()
            .init_resource::<ConsoleState>()
            .init_resource::<NativeClipboard>()
            .init_resource::<frame::HudInputView>()
            .init_resource::<ConsoleInputState>()
            .init_resource::<KeyBinds>()
            .init_resource::<ConsoleCommandQueue>()
            .init_resource::<ConsoleDispatch>()
            .init_resource::<ConsoleRegistry>()
            .init_resource::<crate::ConsoleQueue>()
            .init_resource::<crate::ConsoleLine>()
            .init_resource::<crate::cinematic::ScriptPlayback>()
            .on_scope_exit(frame::MatchScope::Live, |world| {
                world
                    .run_system_cached(crate::cinematic::clear_script_cinematic)
                    .expect("lifecycle clear_script_cinematic");
            })
            .init_resource::<crate::weapon_dispatch::CompletionSlot>()
            .on_scope_exit(frame::MatchScope::Live, |world| {
                world
                    .run_system_cached(crate::weapon_dispatch::clear_weapon_arg_completions)
                    .expect("lifecycle clear_weapon_arg_completions");
            })
            .init_resource::<crate::user_settings::PendingMenuBinding>()
            .init_resource::<crate::user_settings::UserSettingsPersistence>()
            .init_resource::<crate::game_folders::FolderPicks>()
            .init_resource::<crate::saved_position::SavedPosition>()
            .init_resource::<sim::LocalPlayerProfile>()
            .init_resource::<sim::LocalKeyBindings>()
            .init_resource::<crate::local_profile::ProfilePersistence>()
            .init_resource::<crate::local_account::AccountPersistence>()
            .init_resource::<sim::LocalPlayerData>()
            .add_message::<ConsoleCommand>()
            .add_message::<frame::TestControllerRumble>()
            .add_systems(
                Startup,
                (
                    setup_console,
                    crate::user_settings::load_user_settings,
                    crate::local_input::sync,
                    crate::local_profile::load,
                    crate::local_account::load,
                )
                    .chain(),
            )
            .add_systems(BeforeNativeInput, feed_console_keyboard)
            .add_systems(
                PreUpdate,
                trace_input_events
                    .before(handle_console_input)
                    .run_if(perf::enabled),
            )
            .add_systems(
                PreUpdate,
                crate::local_input::sync.before(publish_client_action_input),
            )
            .init_resource::<frame::ActivePad>()
            .init_resource::<frame::InputDevices>()
            .init_resource::<frame::UiPointerFree>()
            .init_resource::<frame::UiOverlayInput>()
            .add_systems(
                PreUpdate,
                (
                    crate::gamepad::track_active_pad,
                    crate::gamepad::drive_menus_with_pad,
                )
                    .chain()
                    .before(publish_client_action_input),
            )
            .add_systems(
                Update,
                crate::user_settings::apply_pad_layout_setting
                    .after(crate::user_settings::consume_menu_binding)
                    .before(crate::user_settings::sync_binding_view),
            )
            .add_systems(
                PreUpdate,
                (
                    handle_console_input,
                    crate::chat::keyboard,
                    handle_console_pointer,
                    isolate_gameplay_input,
                    expire_pressed_inputs,
                    publish_ui_input_capture,
                    publish_client_action_input.in_set(frame::InMatch),
                    sync_cursor_grab,
                )
                    .chain(),
            )
            .add_systems(
                Update,
                (
                    (
                        crate::startup::drain_stdin,
                        drain_startup_queue.before(dispatch_console_command),
                        dispatch_console_command.in_set(ConsoleDispatchSet),
                        dispatch_menu_commands,
                        handle_input_commands,
                        apply_console_os_paste,
                        (
                            crate::local_account::route_unlock_commands,
                            crate::feature_dispatch::route_replay_commands,
                        )
                            .chain(),
                        crate::feature_dispatch::route_ui_commands,
                        (
                            crate::frontend::route,
                            crate::class_menu::route,
                            crate::barracks_menu::route,
                            crate::campaign_menu::route,
                        )
                            .chain(),
                        crate::feature_dispatch::route_capture_commands,
                        (
                            crate::feature_dispatch::route_state_dump_commands,
                            crate::feature_dispatch::route_sound_commands.in_set(frame::InMatch),
                        ),
                        crate::feature_dispatch::route_hitvol_commands,
                        crate::feature_dispatch::route_input_program.in_set(frame::InMatch),
                        crate::feature_dispatch::route_debug_feature_commands
                            .in_set(frame::InMatch),
                        crate::feature_dispatch::route_session_commands,
                        crate::feature_dispatch::resume_lifecycle_commands,
                        (
                            crate::barracks_menu::sync_profile.in_set(frame::InMatch),
                            crate::class_dispatch::route_class_commands.in_set(frame::InMatch),
                        )
                            .chain(),
                        crate::class_dispatch::complete_pending_spawn.in_set(frame::InMatch),
                        crate::weapon_dispatch::refresh_weapon_arg_completions
                            .in_set(frame::InMatch),
                        (
                            crate::weapon_dispatch::route_weapon_commands,
                            crate::weapon_dispatch::anim::route,
                        )
                            .chain(),
                    )
                        .chain(),
                    (
                        (
                            crate::debug_move::route_debug_move_commands,
                            crate::saved_position::route_saved_position_commands,
                        ),
                        crate::debug_script_mover::route_debug_script_mover_commands,
                        crate::debug_draw_method::route_debug_draw_method_commands,
                        crate::debug_view_proj::route_view_proj_commands,
                        (
                            crate::debug_dof::route.in_set(frame::InMatch),
                            crate::debug_distortion::route.in_set(frame::InMatch),
                            crate::debug_glow::route.in_set(frame::InMatch),
                            crate::debug_vision::route.in_set(frame::InMatch),
                        )
                            .chain(),
                        crate::debug_fog::route.in_set(frame::InMatch),
                        crate::debug_smc::route_smc_enable_commands,
                        crate::debug_sm::route_sm_commands,
                        crate::debug_lod::route_lod_ramp_commands,
                        crate::debug_cg_gun::route_cg_gun_commands.in_set(frame::InMatch),
                        crate::debug_cl_yawspeed::route_cl_yawspeed_commands,
                        crate::debug_fx::route_debug_fx_commands,
                        crate::debug_fx_marks::route_fx_mark_commands,
                        (
                            crate::user_settings::native_menu_settings,
                            crate::user_settings::consume_menu_binding,
                            crate::game_folders::game_folder_menu,
                            crate::community_servers::community_server_menu,
                        )
                            .chain(),
                        crate::user_settings::sync_binding_view,
                        crate::user_settings::apply_master_volume,
                        crate::user_settings::sync_player_name.in_set(frame::InMatch),
                        crate::user_settings::save_user_settings,
                        update_console_ui,
                    )
                        .chain(),
                )
                    .chain()
                    .in_set(ClientSet::Diag),
            )
            .add_systems(
                Last,
                (
                    crate::feature_dispatch::request_exit,
                    crate::local_profile::save,
                    crate::local_account::save,
                    crate::feature_dispatch::exit_process,
                )
                    .chain(),
            );
        app.add_systems(
            Update,
            (
                crate::cinematic::route,
                crate::cinematic::start_load_cinematic,
                crate::cinematic::sync_script_cinematic,
                crate::cinematic::tick.run_if(resource_exists::<crate::cinematic::Cinematic>),
                crate::cinematic::publish_video,
            )
                .chain()
                .in_set(ClientSet::Diag),
        );
        crate::diagnostics::register_diagnostics_mirror(app);
    }
}

fn drain_startup_queue(
    mut startup: ResMut<crate::ConsoleQueue>,
    mut queue: ResMut<ConsoleCommandQueue>,
) {
    for command in startup.drain() {
        queue.0.push_back(command);
    }
}

fn dispatch_menu_commands(
    mut incoming: MessageReader<frame::UiExecCommand>,
    mut pending: Local<std::collections::VecDeque<ConsoleCommand>>,
    mut submitted: MessageWriter<ConsoleCommand>,
    registry: Res<ConsoleRegistry>,
    time: Res<Time>,
    mut delay: Local<f32>,
    mut reported: Local<std::collections::HashSet<String>>,
) {
    for exec in incoming.read() {
        pending.extend(ConsoleCommand::parse_script(&exec.text));
    }
    if *delay > 0.0 {
        *delay = (*delay - time.delta_secs()).max(0.0);
        return;
    }
    while let Some(mut command) = pending.pop_front() {
        if command.name.eq_ignore_ascii_case("wait") {
            *delay = command
                .args
                .first()
                .and_then(|s| s.trim_end_matches('s').parse().ok())
                .unwrap_or(0.0);
            break;
        }
        if registry.resolve(&command.name).is_none() {
            if reported.insert(command.name.clone()) {
                diag::warn!(Ui, "menu: unsupported engine command `{}`", command.name);
            }
            continue;
        }
        command.interactive = true;
        command.background = true;
        submitted.write(command);
    }
}

fn trace_input_events(
    mut keys: MessageReader<KeyboardInput>,
    mut buttons: MessageReader<MouseButtonInput>,
    mut motion: MessageReader<MouseMotion>,
    mut wheel: MessageReader<MouseWheel>,
    pad: Res<Gamepads>,
) {
    let keyboard = keys.read().count() as i64;
    let mouse_buttons = buttons.read().count() as i64;
    let mouse_motion = motion
        .read()
        .filter(|event| event.delta != Vec2::ZERO)
        .count() as i64;
    let mouse_wheel = wheel
        .read()
        .filter(|event| event.x != 0.0 || event.y != 0.0)
        .count() as i64;
    let gamepad = pad
        .events()
        .iter()
        .filter(|event| !matches!(event, GamepadEvent::Connection { .. }))
        .count() as i64;
    perf::instant!("benchmark_input", "iw4l.frame", |ctx| {
        ctx.arg("keyboard", keyboard);
        ctx.arg("mouse_buttons", mouse_buttons);
        ctx.arg("mouse_motion", mouse_motion);
        ctx.arg("mouse_wheel", mouse_wheel);
        ctx.arg("gamepad", gamepad);
    });
}

fn isolate_gameplay_input(
    console: Res<ConsoleState>,
    chat: Option<Res<crate::chat::ChatState>>,
    mut input: ResMut<InputFrame>,
    mut mouse: MessageReader<MouseMotion>,
) {
    if !console.open && !chat.as_ref().is_some_and(|chat| chat.captures_input()) {
        return;
    }
    input.keys.reset_all();
    for _ in mouse.read() {}
}

#[derive(Default)]
struct PhysicalInputState {
    active_pad: Option<PadId>,
    blocked: std::collections::HashSet<BindButton>,
    movement_ready: bool,
    look_ready: bool,
    mouse_activity: f32,
    mouse_activity_start: f32,
    prompts: Option<bool>,
}

fn publish_ui_input_capture(
    console: Res<ConsoleState>,
    chat: Option<Res<crate::chat::ChatState>>,
    mut hud_input: ResMut<frame::HudInputView>,
) {
    hud_input.console_open =
        console.open || chat.as_ref().is_some_and(|chat| chat.captures_input());
}

#[derive(bevy_ecs::system::SystemParam)]
struct KeyboardMouseInput<'w, 's> {
    // The clock `sample_client_input` reads: a press and the samples that
    // time its hold must agree.
    time: Res<'w, Time<Real>>,
    frame: Res<'w, InputFrame>,
    motion: MessageReader<'w, 's, MouseMotion>,
    wheel: MessageReader<'w, 's, MouseWheel>,
    wheel_carry: Local<'s, f32>,
    scripted: ResMut<'w, ConsoleInputState>,
}

#[derive(bevy_ecs::system::SystemParam)]
struct UiControlCapture<'w> {
    console: Res<'w, ConsoleState>,
    chat: Option<Res<'w, crate::chat::ChatState>>,
    script_menus: hud::MenuState<'w>,
    overlay: Res<'w, frame::UiOverlayInput>,
}

#[expect(
    clippy::type_complexity,
    reason = "Bevy system parameters keep scheduler resource access explicit."
)]
fn publish_client_action_input(
    mut input: KeyboardMouseInput,
    binds: Res<KeyBinds>,
    capture: UiControlCapture,
    mut hud_input: ResMut<frame::HudInputView>,
    settings: Res<frame::GameSettings>,
    mut out: ResMut<ClientActionInput>,
    (gamepad, mut devices, mut physical, prediction, presented, local): (
        crate::gamepad::ActiveGamepad,
        ResMut<frame::InputDevices>,
        Local<PhysicalInputState>,
        Res<net::ClientPredictionState>,
        Res<PresentedSnapshot>,
        Res<net::LocalPresentClient>,
    ),
) {
    if input.time.elapsed_secs() - physical.mouse_activity_start > 0.3 {
        physical.mouse_activity = 0.0;
        physical.mouse_activity_start = input.time.elapsed_secs();
    }
    let pad = gamepad.get();
    let inputs = BindInputs::new(&input.frame.keys, &input.frame.mouse).with_pad(pad);
    let owner_changed = physical.active_pad != gamepad.id();
    physical.active_pad = gamepad.id();
    if owner_changed {
        physical.blocked.retain(|button| !button.is_pad());
        physical.movement_ready = true;
        physical.look_ready = true;
        out.pad_turn_rate = [0.0; 2];
        out.pad_lockon = None;
        out.pad_autoaim = None;
        devices.aiming_with_pad = false;
    }
    out.pad_aim_assist = 0;
    out.pad_move = [0.0; 2];
    out.pad_look = [0.0; 2];
    out.pad_look_delta = [0.0; 2];
    out.pad_deflection = 0.0;
    out.mouse_x = 0.0;
    out.mouse_y = 0.0;
    out.frame_msec = key_frame_msec(input.time.delta_secs());
    out.now_msec = frame_time_msec(input.time.elapsed_secs());
    out.sensitivity = settings.sensitivity;
    if out.m_yaw == 0.0 {
        out.m_yaw = 0.022;
    }
    out.m_pitch = if settings.invert_mouse { -0.022 } else { 0.022 };
    if out.fov_scale == 0.0 {
        out.fov_scale = 1.0;
    }
    let now = out.now_msec;
    let frame = out.frame_msec;
    if binds.is_changed() {
        *input.wheel_carry = 0.0;
    }
    let modal_captured = capture
        .chat
        .as_ref()
        .is_some_and(|chat| chat.captures_input())
        || capture.console.open
        || capture
            .script_menus
            .is_some_and(|menus| menus.captures_input())
        || input.frame.keys.just_pressed(KeyCode::Escape)
        || pad.is_some_and(|pad| pad.just_pressed(GamepadButton::Start));
    let captured = !devices.focused || modal_captured || capture.overlay.0;
    physical.blocked.retain(|button| inputs.pressed(*button));

    let akimbo = prediction
        .0
        .predicted_local()
        .or_else(|| presented.player(local.0))
        .is_some_and(|ps| ps.last_weapon_hand == 1);
    let mut current = [0; input_iw4::KEY_COUNT];
    for (button, id) in binds.iter() {
        let id = crate::binds::gameplay_binding(button, id, akimbo);
        let key_num = host_keynum(button);
        if key_num < current.len() {
            current[key_num] = id;
            let remapped = out.client.keys[key_num].binding != id;
            if remapped || captured || (owner_changed && button.is_pad()) {
                if out.client.keys[key_num].down != 0 {
                    key_event(&mut out.client, key_num, false, now, frame);
                }
                if inputs.pressed(button) && (captured || remapped || !inputs.just_pressed(button))
                {
                    physical.blocked.insert(button);
                }
            }
        }
    }
    for (key_num, id) in current.into_iter().enumerate() {
        if out.client.keys[key_num].binding != id {
            if out.client.keys[key_num].down != 0 {
                key_event(&mut out.client, key_num, false, now, frame);
            }
            out.client.keys[key_num].binding = id;
        }
    }
    if captured {
        let mut mouse_activity = 0.0;
        for event in input.motion.read() {
            mouse_activity += event.delta.x.abs() + event.delta.y.abs();
        }
        if devices.focused {
            physical.mouse_activity += mouse_activity;
            if physical.mouse_activity >= 2.0 {
                devices.pad_prompts = false;
                physical.mouse_activity = 0.0;
            }
        }
        input.wheel.clear();
        input.scripted.take_mouse();
        *input.wheel_carry = 0.0;
        for key_num in 0..input_iw4::KEY_COUNT {
            if out.client.keys[key_num].down != 0 {
                key_event(&mut out.client, key_num, false, now, frame);
            }
        }
        let keys = out.client.keys;
        out.scripted_ids.clear();
        out.client = input_iw4::ClientInput {
            keys,
            ..Default::default()
        };
        out.pad_turn_rate = [0.0; 2];
        out.pad_lockon = None;
        out.pad_autoaim = None;
        out.pad_was_ads = false;
        devices.aiming_with_pad = false;
        physical.movement_ready = false;
        physical.look_ready = false;
    } else {
        out.pad_sensitivity = settings.pad_look_sensitivity();
        out.pad_invert = settings.pad_invert;
        out.pad_ads_sensitivity = settings.pad_ads_sensitivity;
        out.pad_acceleration = settings.pad_acceleration;
        if let Some(pad) = pad {
            let sticks = crate::gamepad::sticks(pad, &settings);
            physical.movement_ready |= sticks.movement == Vec2::ZERO;
            physical.look_ready |= sticks.look == Vec2::ZERO;
            if physical.movement_ready {
                out.pad_move = [sticks.movement.x, sticks.movement.y];
            }
            if physical.look_ready {
                let look = crate::gamepad::shaped_look(sticks.look, &settings);
                out.pad_look = [look.x, look.y];
                out.pad_deflection = sticks.look.length();
            }
        }
        for (button, _) in binds.iter() {
            let key_num = host_keynum(button);
            if key_num >= input_iw4::KEY_COUNT || physical.blocked.contains(&button) {
                continue;
            }
            if inputs.just_pressed(button) {
                key_event(&mut out.client, key_num, true, now, frame);
            }
            if !inputs.pressed(button) && out.client.keys[key_num].down != 0 {
                key_event(&mut out.client, key_num, false, now, frame);
            }
        }
        for event in input.wheel.read() {
            let steps = wheel_detents(event.unit, event.y, &mut input.wheel_carry);
            let button = if steps > 0 {
                BindButton::WheelUp
            } else {
                BindButton::WheelDown
            };
            for _ in 0..steps.unsigned_abs() {
                pulse_wheel_binding(&binds, &mut out.client, button, now, frame);
            }
            if steps != 0 {
                devices.pad_prompts = false;
            }
        }

        let (sx, sy) = input.scripted.take_mouse();
        let (rx, ry) = input.scripted.mouse_rate().unwrap_or((0.0, 0.0));
        out.mouse_x += sx + rx;
        out.mouse_y += sy + ry;

        for event in input.motion.read() {
            out.mouse_x += event.delta.x;
            out.mouse_y += event.delta.y;
        }
        let mouse_moved = out.mouse_x != 0.0 || out.mouse_y != 0.0;
        if mouse_moved {
            devices.aiming_with_pad = false;
            out.pad_look = [0.0; 2];
            out.pad_deflection = 0.0;
            out.pad_turn_rate = [0.0; 2];
            physical.mouse_activity += out.mouse_x.abs() + out.mouse_y.abs();
            if physical.mouse_activity >= 2.0 {
                devices.pad_prompts = false;
                physical.mouse_activity = 0.0;
            }
        } else if out.pad_deflection > 0.0 {
            devices.aiming_with_pad = true;
        }
    }
    if !modal_captured {
        let scripted_now: std::collections::BTreeSet<u32> = input.scripted.ids().collect();
        let down: Vec<u32> = scripted_now
            .difference(&out.scripted_ids)
            .copied()
            .collect();
        let up: Vec<u32> = out
            .scripted_ids
            .difference(&scripted_now)
            .copied()
            .collect();
        for id in down {
            let extra = now.wrapping_sub(frame as i32);
            let extra = if extra == 0 { -(frame as i32) } else { extra };
            input_cmd(&mut out.client, id, SCRIPT_KEYNUM, extra, frame);
        }
        for id in up {
            if let Some(up_id) = key_up_command_id(id) {
                input_cmd(&mut out.client, up_id, SCRIPT_KEYNUM, now, frame);
            }
        }
        out.scripted_ids = scripted_now;
    }
    if devices.focused
        && (input.frame.keys.get_just_pressed().next().is_some()
            || input.frame.mouse.get_just_pressed().next().is_some())
    {
        devices.pad_prompts = false;
        physical.mouse_activity = 0.0;
    }
    let prompts = devices.pad_prompts;
    if physical.prompts == Some(prompts) && !binds.is_changed() {
        return;
    }
    physical.prompts = Some(prompts);
    let mut labels: Vec<_> = binds
        .iter()
        .filter(|(button, _)| button.is_pad() == devices.pad_prompts)
        .collect();
    labels.sort_by_key(|(button, _)| host_keynum(*button));
    hud_input.binding_keys.clear();
    hud_input.use_key = None;
    hud_input.action_slot_keys = [None, None, None, None];
    for (button, id) in labels {
        let label = match button {
            BindButton::Pad(button) => button.icon_prompt().to_owned(),
            _ => crate::binds::display_button(button).to_uppercase(),
        };
        if let Some(command) = binds.binding_name(button) {
            hud_input
                .binding_keys
                .entry(command.to_owned())
                .or_insert_with(|| label.clone());
            if matches!(command, "+activate" | "+usereload") && hud_input.use_key.is_none() {
                hud_input.use_key = Some(label.clone());
            }
        }
        for (index, key) in hud_input.action_slot_keys.iter_mut().enumerate() {
            if id == 15 + index as u32 * 2 && key.is_none() {
                *key = Some(label.clone());
            }
        }
    }
}

#[derive(bevy_ecs::system::SystemParam)]
struct WindowCursorGrab<'w, 's> {
    focused: MessageReader<'w, 's, WindowFocused>,
    entered: MessageReader<'w, 's, CursorEntered>,
    windows: Option<ResMut<'w, WindowRuntime>>,
}

impl WindowCursorGrab<'_, '_> {
    /// Hold the pointer for as long as gameplay owns it, and take it back whenever
    /// the window does.
    ///
    /// The grab is not ours alone to keep: a compositor drops the constraint when
    /// the window loses focus or the pointer leaves the surface. The native window
    /// adapter re-requests the grab whenever `CursorOptions` changes. Asking for
    /// the mode we already hold is a no-op inside winit, so regaining focus first
    /// releases the grab and lets the next frame take it again. Without that bounce
    /// a window that came back from an alt-tab, an overview or a notification keeps
    /// a `Locked` label over a pointer nothing is holding, and on a compositor that
    /// only reports relative motion to a held pointer the view stops turning while
    /// every key, and the console, still work.
    fn sync(&mut self, grab: bool) {
        let mut returned = false;
        for ev in self.focused.read() {
            returned |= ev.focused;
        }
        returned |= self.entered.read().count() > 0;

        let Some(cursor) = self
            .windows
            .as_deref_mut()
            .map(|runtime| &mut runtime.cursor)
        else {
            return;
        };
        let want = if grab {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
        if returned && want != CursorGrabMode::None && cursor.grab_mode == want {
            // Drop it visibly held but actually loose, and re-take it next frame.
            // The cursor stays hidden across the gap, so the player sees nothing.
            cursor.grab_mode = CursorGrabMode::None;
            return;
        }
        if cursor.grab_mode != want {
            cursor.grab_mode = want;
            cursor.visible = want == CursorGrabMode::None;
            let grab_label = if grab { "locked" } else { "none" };
            diag::event!(Input, Debug, "cursor", "cursor grab={grab_label}");
        }
    }
}

fn sync_cursor_grab(
    free_pointer: Res<frame::UiPointerFree>,
    console: Res<ConsoleState>,
    chat: Option<Res<crate::chat::ChatState>>,
    script_menus: hud::MenuState<'_>,
    screen: Option<Res<AppScreen>>,
    mut cursor: WindowCursorGrab,
) {
    let menu_open = script_menus.is_some_and(|m| m.captures_input());
    let in_game = screen
        .as_ref()
        .is_some_and(|s| matches!(**s, AppScreen::InGame));
    let grab = in_game
        && !console.open
        && !chat.as_ref().is_some_and(|chat| chat.open)
        && !menu_open
        && !free_pointer.0;
    cursor.sync(grab);
}

fn setup_console(
    mut registry: ResMut<ConsoleRegistry>,
    mut binds: ResMut<KeyBinds>,
    weapon_completions: Res<crate::weapon_dispatch::CompletionSlot>,
) {
    binds.apply_defaults();
    if registry.resolve("hold").is_none() {
        registry.register(
            crate::CommandSpec::new("hold")
                .usage("hold <+input> — keep an input active until release")
                .arg(crate::StaticCompleter::new(command_names())),
        );
    }
    if registry.resolve("press").is_none() {
        registry.register(
            crate::CommandSpec::new("press")
                .usage("press <+input> [seconds] — hold an input, then release it")
                .arg(crate::StaticCompleter::new(command_names())),
        );
    }
    if registry.resolve("mousemove").is_none() {
        registry.register(
            crate::CommandSpec::new("mousemove")
                .usage("mousemove <dx> [dy] — inject one-shot mouse pixels"),
        );
    }
    if registry.resolve("mouserate").is_none() {
        registry.register(
            crate::CommandSpec::new("mouserate")
                .usage("mouserate <dx> [dy] — add mouse pixels every frame until mouserate 0"),
        );
    }
    if registry.resolve("release").is_none() {
        registry.register(
            crate::CommandSpec::new("release")
                .usage("release <+input|all> — stop a held console input")
                .arg(crate::StaticCompleter::new(command_names().chain(["all"]))),
        );
    }
    if registry.resolve("bind").is_none() {
        registry.register(
            crate::CommandSpec::new("bind")
                .usage("bind [key] [command] — set or list key binds")
                .arg(crate::StaticCompleter::new(BINDABLE_KEYS.iter().copied()))
                .arg(crate::StaticCompleter::new(command_names())),
        );
    }
    if registry.resolve("unbind").is_none() {
        registry.register(
            crate::CommandSpec::new("unbind")
                .usage("unbind <key> — clear a key bind")
                .arg(crate::StaticCompleter::new(BINDABLE_KEYS.iter().copied())),
        );
    }
    if registry.resolve("unbindall").is_none() {
        registry.register(
            crate::CommandSpec::new("unbindall").usage("unbindall — clear every key bind"),
        );
    }
    if registry.resolve("binddefaults").is_none() {
        registry.register(
            crate::CommandSpec::new("binddefaults")
                .usage("binddefaults — restore the default control script"),
        );
    }
    if registry.resolve("con_toggle").is_none() {
        registry.register(
            crate::CommandSpec::new("con_toggle")
                .usage("con_toggle — open/close the overlay (debug)"),
        );
    }
    if registry.resolve("con_feed").is_none() {
        registry.register(
            crate::CommandSpec::new("con_feed")
                .usage("con_feed <text> — inject KeyboardInput.text (debug; not OS winit)"),
        );
    }
    if registry.resolve("con_paste").is_none() {
        registry.register(
            crate::CommandSpec::new("con_paste")
                .usage("con_paste — insert OS clipboard into the prompt (debug)"),
        );
    }

    let presets: Vec<String> = ui::showcase_classes()
        .iter()
        .map(|preset| preset.name.to_owned())
        .collect();
    if registry.resolve("class").is_none() {
        registry.register(
            crate::CommandSpec::new("class")
                .usage("class [name|index] — list presets, or select one for spawn")
                .arg(crate::StaticCompleter::new(presets.clone())),
        );
    }
    registry.register(
        crate::CommandSpec::new("mark")
            .usage("mark <label> — log a monotonic engine timestamp for external timing"),
    );
    if registry.resolve("spawn").is_none() {
        registry.register(
            crate::CommandSpec::new("spawn")
                .usage("spawn [name|index] — Equip the selected class and enter the match")
                .arg(crate::StaticCompleter::new(presets)),
        );
    }
    if registry.resolve("unlock").is_none() {
        registry.register(
            crate::CommandSpec::new("unlock")
                .usage("unlock <all|reset> — save maximum unlocks or reset progression (main menu)")
                .arg(crate::StaticCompleter::new(["all", "reset"])),
        );
    }
    crate::weapon_dispatch::register_weapon_commands(&mut registry, &weapon_completions);
    crate::debug_move::register_debug_move_commands(&mut registry);
    crate::saved_position::register_saved_position_commands(&mut registry);
    crate::debug_script_mover::register_debug_script_mover_commands(&mut registry);
    crate::debug_draw_method::register_debug_draw_method_commands(&mut registry);
    crate::debug_view_proj::register_view_proj_commands(&mut registry);
    crate::debug_dof::register(&mut registry);
    crate::debug_glow::register(&mut registry);
    crate::debug_vision::register(&mut registry);
    crate::debug_distortion::register(&mut registry);
    crate::debug_fog::register(&mut registry);
    crate::debug_smc::register_smc_enable_commands(&mut registry);
    crate::debug_sm::register_sm_commands(&mut registry);
    crate::debug_lod::register_lod_ramp_commands(&mut registry);
    crate::debug_cg_gun::register_cg_gun_commands(&mut registry);
    crate::debug_cl_yawspeed::register_cl_yawspeed_command(&mut registry);
    crate::cinematic::register(&mut registry);
    crate::debug_fx::register_debug_fx_commands(&mut registry);
    crate::debug_fx_marks::register_fx_mark_commands(&mut registry);
    binds.apply_defaults();

    let maps = asset_transport::games_root()
        .map(|root| asset_transport::list_mp_maps(&root))
        .unwrap_or(Vec::new());
    crate::feature_dispatch::register_feature_commands(&mut registry, &maps);
    crate::frontend::register(&mut registry);
    crate::class_menu::register(&mut registry);
    crate::barracks_menu::register(&mut registry);
    crate::campaign_menu::register(&mut registry);
}

fn is_console_input(word: &str) -> bool {
    is_bind_command(word)
}

fn expire_pressed_inputs(time: Res<Time>, mut inputs: ResMut<ConsoleInputState>) {
    inputs.tick(time.delta_secs());
}

fn handle_input_commands(
    mut events: MessageReader<ConsoleCommand>,
    mut inputs: ResMut<ConsoleInputState>,
    mut binds: ResMut<KeyBinds>,
    mut console: ResMut<ConsoleState>,
    settings: Res<ConsoleSettings>,
) {
    for command in events.read() {
        let mut command = command.clone();
        if matches!(command.name.as_str(), "hold" | "press" | "release")
            && command
                .args
                .first()
                .is_some_and(|arg| matches!(arg.as_str(), "+actionslot" | "-actionslot"))
            && command.args.len() >= 2
        {
            let slot = command.args.remove(1);
            command.args[0].push(' ');
            command.args[0].push_str(&slot);
        } else if matches!(command.name.as_str(), "+actionslot" | "-actionslot")
            && command.args.len() == 1
        {
            command.name.push(' ');
            command.name.push_str(&command.args[0]);
            command.args.clear();
        }

        match command.name.as_str() {
            name if name.starts_with('+') && is_console_input(name) => {
                inputs.hold(name);
            }
            name if let Some(action) = name.strip_prefix('-') => {
                let plus = format!("+{action}");
                if is_console_input(&plus) {
                    inputs.release(&plus);
                }
            }
            "hold" => match command.args.as_slice() {
                [input] if is_console_input(input) => {
                    inputs.hold(input);
                    console.echo(format!("held: {input}"), settings.log_capacity);
                }
                _ => console.echo("usage: hold <+input>", settings.log_capacity),
            },
            "press" => match command.args.as_slice() {
                [input, rest @ ..] if is_console_input(input) => {
                    let seconds = rest
                        .first()
                        .and_then(|s| s.trim_end_matches(['s', 'S']).parse::<f32>().ok())
                        .unwrap_or(crate::PRESS_SECONDS)
                        .clamp(0.0, 60.0);
                    inputs.press(input, seconds);
                    console.echo(
                        format!("pressed: {input} ({seconds:.2}s)"),
                        settings.log_capacity,
                    );
                }
                _ => console.echo("usage: press <+input> [seconds]", settings.log_capacity),
            },
            "mousemove" => match command.args.as_slice() {
                [dx] => match dx.parse::<f32>() {
                    Ok(x) => {
                        inputs.queue_mouse(x, 0.0);
                        console.echo(format!("mousemove {x} 0"), settings.log_capacity);
                    }
                    Err(_) => console.echo("usage: mousemove <dx> [dy]", settings.log_capacity),
                },
                [dx, dy] => match (dx.parse::<f32>(), dy.parse::<f32>()) {
                    (Ok(x), Ok(y)) => {
                        inputs.queue_mouse(x, y);
                        console.echo(format!("mousemove {x} {y}"), settings.log_capacity);
                    }
                    _ => console.echo("usage: mousemove <dx> [dy]", settings.log_capacity),
                },
                _ => console.echo("usage: mousemove <dx> [dy]", settings.log_capacity),
            },
            "mouserate" => match command.args.as_slice() {
                [dx] => match dx.parse::<f32>() {
                    Ok(x) => {
                        inputs.set_mouse_rate(x, 0.0);
                        console.echo(format!("mouserate {x} 0"), settings.log_capacity);
                    }
                    Err(_) => console.echo("usage: mouserate <dx> [dy]", settings.log_capacity),
                },
                [dx, dy] => match (dx.parse::<f32>(), dy.parse::<f32>()) {
                    (Ok(x), Ok(y)) => {
                        inputs.set_mouse_rate(x, y);
                        console.echo(format!("mouserate {x} {y}"), settings.log_capacity);
                    }
                    _ => console.echo("usage: mouserate <dx> [dy]", settings.log_capacity),
                },
                _ => console.echo("usage: mouserate <dx> [dy]", settings.log_capacity),
            },
            "release" => match command.args.as_slice() {
                [input] if input == "all" => {
                    inputs.clear();
                    console.echo("held inputs cleared", settings.log_capacity);
                }
                [input] if is_console_input(input) => {
                    inputs.release(input);
                    console.echo(format!("released: {input}"), settings.log_capacity);
                }
                _ => console.echo("usage: release <+input|all>", settings.log_capacity),
            },
            "bind" => match command.args.as_slice() {
                [] => {
                    let lines = binds.list_lines();
                    if lines.is_empty() {
                        console.echo("no binds", settings.log_capacity);
                    } else {
                        for line in lines {
                            console.echo(line, settings.log_capacity);
                        }
                    }
                }
                args => match binds.apply_script(&format!(
                    "bind {}",
                    args.iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>()
                        .join(" ")
                )) {
                    echoes if !echoes.is_empty() => {
                        for line in echoes {
                            console.echo(line, settings.log_capacity);
                        }
                    }
                    _ => {}
                },
            },
            "unbind" => {
                for line in binds.apply_script(&format!("unbind {}", command.args.join(" "))) {
                    console.echo(line, settings.log_capacity);
                }
            }
            "unbindall" => {
                binds.clear_all();
                console.echo("unbindall", settings.log_capacity);
            }
            "binddefaults" => {
                binds.apply_defaults();
                console.echo("restored default binds", settings.log_capacity);
            }

            "con_toggle" => {
                console.open = !console.open;
                let line = if console.open {
                    "console open"
                } else {
                    "console closed"
                };
                console.echo(line, settings.log_capacity);
            }
            "con_feed" => {
                let text = command.args.join(" ");
                if text.is_empty() {
                    console.echo("usage: con_feed <text>", settings.log_capacity);
                } else {
                    console.pending_feed = Some(text);
                }
            }
            "con_paste" => {
                console.pending_os_paste = true;
            }
            _ => {}
        }
    }
}

fn feed_console_keyboard(
    mut state: ResMut<ConsoleState>,
    mut writer: MessageWriter<KeyboardInput>,
    window: Option<Res<WindowRuntime>>,
) {
    state.feed_n = 0;
    let Some(text) = state.pending_feed.take() else {
        return;
    };
    if !state.open {
        return;
    }
    if window.is_none() {
        return;
    }
    state.feed_n = text.chars().count();
    for ch in text.chars() {
        let logical = Key::Character(ch.to_string().into());
        let commit = Some(ch.to_string());
        writer.write(KeyboardInput::wrap(frame::input::KeyboardInputValue {
            key_code: None,
            logical_key: logical.clone(),
            state: ButtonState::Pressed,
            text: commit,
            repeat: false,
        }));
        writer.write(KeyboardInput::wrap(frame::input::KeyboardInputValue {
            key_code: None,
            logical_key: logical,
            state: ButtonState::Released,
            text: None,
            repeat: false,
        }));
    }
}

fn apply_console_os_paste(
    mut state: ResMut<ConsoleState>,
    settings: Res<ConsoleSettings>,
    mut clipboard: ResMut<NativeClipboard>,
) {
    state.clipboard_read = None;
    if !state.pending_os_paste {
        return;
    }
    state.pending_os_paste = false;
    if !state.open {
        state.echo("con_paste: console closed", settings.log_capacity);
        return;
    }
    paste(&mut state, &settings, &mut clipboard);
}

fn paste(state: &mut ConsoleState, settings: &ConsoleSettings, clipboard: &mut NativeClipboard) {
    match clipboard.get_text() {
        Ok(text) if text.is_empty() => {
            state.clipboard_read = Some("empty");
            state.echo("clipboard empty", settings.log_capacity);
        }
        Ok(text) => {
            let n = text.chars().count();
            state.clipboard_read = Some("ok");
            state
                .editor
                .insert(&crate::input::normalize_command_paste(&text));
            state.leave_history_browse();
            state.echo(format!("pasted {n} chars"), settings.log_capacity);
        }
        Err(error) => {
            state.clipboard_read = Some("err");
            state.echo(
                format!("clipboard read failed: {error}"),
                settings.log_capacity,
            );
        }
    }
}

fn handle_console_input(
    input: Res<InputFrame>,
    mut events: MessageReader<KeyboardInput>,
    mut state: ResMut<ConsoleState>,
    mut clipboard: ResMut<NativeClipboard>,
    registry: Res<ConsoleRegistry>,
    settings: Res<ConsoleSettings>,
    mut queue: ResMut<ConsoleCommandQueue>,
) {
    let keys = &input.keys;
    let logical_keys = &input.logical;
    if keys.just_pressed(KeyCode::Backquote) {
        state.open = !state.open;
        state.editor.anchor = None;
        clear_scrollback_selection(&mut state);
        events.clear();
        return;
    }
    if !state.open {
        clear_scrollback_selection(&mut state);
        events.clear();
        return;
    }
    let control = keys.pressed(KeyCode::ControlLeft)
        || keys.pressed(KeyCode::ControlRight)
        || logical_keys.pressed(Key::Named(NamedKey::Control));
    let shift = keys.pressed(KeyCode::ShiftLeft)
        || keys.pressed(KeyCode::ShiftRight)
        || logical_keys.pressed(Key::Named(NamedKey::Shift));
    let mut want_submit = false;
    for event in events.read().filter(|event| event.state.is_pressed()) {
        if control {
            match event.key_code {
                Some(KeyCode::KeyW) => {
                    state.editor.kill_word();
                    state.leave_history_browse();
                    continue;
                }
                Some(KeyCode::KeyU) => {
                    state.editor.take();
                    state.leave_history_browse();
                    continue;
                }
                Some(KeyCode::KeyA) => {
                    state.editor.move_to(0, shift);
                    continue;
                }
                Some(KeyCode::KeyE) => {
                    let end = state.editor.line.chars().count();
                    state.editor.move_to(end, shift);
                    continue;
                }
                Some(KeyCode::KeyV) => {
                    state.pending_os_paste = true;
                    continue;
                }
                Some(KeyCode::KeyC | KeyCode::KeyX) => {
                    let copied = state.editor.selected_text().map(str::to_owned);
                    if let Some(text) = copied {
                        let result = clipboard.set_text(&text);
                        if result.is_ok() && event.key_code == Some(KeyCode::KeyX) {
                            state.editor.delete_selection();
                        }
                    }
                    continue;
                }
                _ => {}
            }
        }
        match &event.logical_key {
            Key::Named(NamedKey::Escape) => {
                state.open = false;
                state.editor.anchor = None;
                clear_scrollback_selection(&mut state);
                return;
            }
            Key::Named(NamedKey::ArrowLeft) => state.editor.move_horizontal(false, shift),
            Key::Named(NamedKey::ArrowRight) => state.editor.move_horizontal(true, shift),
            Key::Named(NamedKey::Home) => state.editor.move_to(0, shift),
            Key::Named(NamedKey::End) => {
                let end = state.editor.line.chars().count();
                state.editor.move_to(end, shift);
            }
            Key::Named(NamedKey::Backspace) => {
                state.editor.erase(true);
                state.leave_history_browse();
            }
            Key::Named(NamedKey::Delete) => {
                state.editor.erase(false);
                state.leave_history_browse();
            }
            Key::Named(NamedKey::ArrowUp) => {
                if !((state.history_cursor.is_some() || state.editor.line.is_empty())
                    && state.history_recall(true))
                {
                    let len = console_suggestions(&state, &registry).len();
                    if len > 0 {
                        state.editor.selected = (state.editor.selected + 1) % len;
                    }
                }
            }
            Key::Named(NamedKey::ArrowDown) => {
                if state.history_cursor.is_some() {
                    state.history_recall(false);
                } else {
                    let len = console_suggestions(&state, &registry).len();
                    if len > 0 {
                        state.editor.selected = (state.editor.selected + len - 1) % len;
                    }
                }
            }
            Key::Named(NamedKey::Tab) => {
                let suggestions = console_suggestions(&state, &registry);
                if state.editor.accept(&suggestions) {
                    state.leave_history_browse();
                }
            }
            Key::Named(NamedKey::Enter) => want_submit = true,
            _ if !control => {
                if let Some(text) = &event.text {
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    if !text.is_empty() {
                        state.editor.insert(&text);
                        state.leave_history_browse();
                    }
                }
            }
            _ => {}
        }
    }
    if want_submit {
        if state.history_cursor.is_none() {
            let suggestions = console_suggestions(&state, &registry);
            if !suggestions.is_empty() {
                state.editor.accept(&suggestions);
            }
        }
        let line = state.editor.take();
        state.leave_history_browse();
        if line.trim().is_empty() {
            return;
        }
        state.echo(format!("> {line}"), settings.log_capacity);
        if state.history.last() != Some(&line) {
            state.history.push(line.clone());
            if state.history.len() > 100 {
                state.history.remove(0);
            }
        }
        for command in ConsoleCommand::parse_script(&line) {
            if command.name == "help" {
                for line in registry.help_lines() {
                    state.echo(line, settings.log_capacity);
                }
            } else if command.name == "clear" {
                state.log.clear();
            } else if registry.resolve(&command.name).is_none() {
                state.echo(
                    format!("unknown command `{}`", command.name),
                    settings.log_capacity,
                );
            } else {
                let mut command = command;
                command.interactive = true;
                queue.0.push_back(command);
            }
        }
    }
}

fn clear_scrollback_selection(state: &mut ConsoleState) {
    state.scroll_anchor = None;
    state.scroll_focus = 0;
    state.scroll_sel_n = 0;
    state.scroll_gesture = false;
}

fn world_is_torn(has_world: Option<&frame::LifecycleState>, scene: Option<&WorldScene>) -> bool {
    !has_world.is_some_and(|h| h.scope == frame::MatchScope::Live)
        && !scene.is_some_and(|s| s.spawned)
}

fn promote_interactive_interrupt(
    waiting: bool,
    queue: &mut ConsoleCommandQueue,
    dispatch: &mut ConsoleDispatch,
) {
    if !waiting {
        return;
    }
    let Some(idx) = queue.0.iter().position(|cmd| {
        cmd.interactive && matches!(cmd.name.as_str(), "quit" | "exit" | "disconnect")
    }) else {
        return;
    };
    let Some(cmd) = queue.0.remove(idx) else {
        return;
    };
    let name = cmd.name.clone();
    queue.0.push_front(cmd);
    dispatch.release();
    dispatch.fifo_jumps = dispatch.fifo_jumps.saturating_add(1);
    if matches!(name.as_str(), "quit" | "exit") {
        dispatch.quit_jumps = dispatch.quit_jumps.saturating_add(1);
    }
    diag::info!(
        Console,
        "fifo: interactive jump `{name}` — released FIFO hold (jumps={})",
        dispatch.fifo_jumps
    );
}

fn abort_script_on_wait_timeout(
    kind: &str,
    detail: &str,
    queue: &mut ConsoleCommandQueue,
    console: &mut ConsoleState,
    capacity: usize,
) {
    let before = queue.0.len();
    queue
        .0
        .retain(|cmd| matches!(cmd.name.as_str(), "quit" | "exit" | "finish_run"));
    let kept = queue.0.len();
    let dropped = before - kept;
    let msg = format!(
        "{kind}: timed out after {WAIT_TIMEOUT_SECS:.0}s ({detail}) — \
         script aborted, {dropped} queued commands dropped, kept exit={kept}"
    );
    diag::warn!(Console, "{msg}");
    console.echo(msg, capacity);
}

#[expect(
    clippy::type_complexity,
    clippy::too_many_arguments,
    reason = "Bevy system parameters keep scheduler resource access explicit."
)]
fn dispatch_console_command(
    time: Res<Time<Real>>,
    registry: Res<ConsoleRegistry>,
    mut dispatch: ResMut<ConsoleDispatch>,
    mut queue: ResMut<ConsoleCommandQueue>,
    mut submitted: MessageWriter<ConsoleCommand>,
    mut console: ResMut<ConsoleState>,
    settings: Res<ConsoleSettings>,
    scene: Option<Res<WorldScene>>,
    (screen, class_phase, class_status, player_data): (
        Option<Res<AppScreen>>,
        Option<Res<ui::ClassSelectPhase>>,
        Option<Res<ui::ClassSelectStatus>>,
        Option<Res<sim::LocalPlayerData>>,
    ),
    has_world: Option<Res<frame::LifecycleState>>,
    ambient_booted: Option<Res<audio::MapAmbientBooted>>,
    presented: Option<Res<PresentedSnapshot>>,
    (authority, clock, adopted, client_clock): (
        Option<Res<net::AuthorityWorld>>,
        Option<Res<net::AuthorityClock>>,
        Option<Res<net::LastAdoptedSnapshot>>,
        Option<Res<net::ClientClock>>,
    ),
    local: Option<Res<net::LocalPresentClient>>,
    (mut mark_sequence, headless): (Local<u64>, Option<Res<frame::Headless>>),
) {
    let capacity = settings.log_capacity;
    let world_up = if headless.is_some() {
        has_world
            .as_ref()
            .is_some_and(|h| h.scope == frame::MatchScope::Live)
    } else {
        scene.as_ref().is_some_and(|s| s.spawned)
    };

    let waiting = dispatch.hold.is_some();
    if waiting
        && let Some(index) = queue.0.iter().position(|cmd| {
            cmd.interactive
                && matches!(
                    cmd.name.as_str(),
                    "dump" | "clip" | "screenshot" | "skipvideo"
                )
        })
        && let Some(command) = queue.0.remove(index)
    {
        diag::info!(
            Console,
            "fifo: interactive command `{}` — hold preserved",
            command.name
        );
        submitted.write(command);
        return;
    }
    promote_interactive_interrupt(waiting, &mut queue, &mut dispatch);
    let spawn_refusal = dispatch
        .hold
        .as_ref()
        .is_some_and(|hold| matches!(hold.until, WaitKind::Spawn))
        && class_phase
            .as_ref()
            .is_some_and(|phase| !phase.is_pending());
    if spawn_refusal
        && let Some(reason) = class_status.as_ref().and_then(|status| status.0.as_ref())
    {
        dispatch.release();
        let message = format!("spawn: refused — {reason}");
        diag::warn!(Console, "{message}");
        console.echo(message, capacity);
    }
    if let Some(hold) = dispatch.hold.as_mut() {
        let (ready, detail) = match &hold.until {
            WaitKind::Seconds(secs) => (hold.elapsed >= *secs, "delay elapsed"),
            WaitKind::World => (world_up, "scene spawned"),
            WaitKind::Progression => (
                player_data
                    .as_ref()
                    .is_some_and(|data| data.unlock_data_ready()),
                "native account content ready",
            ),
            WaitKind::Spawn => (
                screen
                    .as_ref()
                    .is_some_and(|screen| matches!(**screen, AppScreen::InGame))
                    && class_phase.as_ref().is_none_or(|phase| !phase.is_pending()),
                "class equipped and screen InGame",
            ),
            WaitKind::SpawnAdmission(_) => (false, "class selection allowed"),
            WaitKind::Torn => (
                world_is_torn(has_world.as_deref(), scene.as_deref()),
                "match torn down",
            ),
            WaitKind::Ambient => (
                ambient_booted.as_ref().is_some_and(|booted| booted.0),
                "MapAmbientBooted",
            ),
            WaitKind::Weapon(weapon) => (
                presented
                    .as_ref()
                    .zip(local.as_ref())
                    .is_some_and(|(presented, local)| {
                        presented
                            .player(local.0)
                            .is_some_and(|player| player.weapon == *weapon)
                    }),
                "held weapon",
            ),
            WaitKind::Move(pose) => (
                presented.as_ref().is_some_and(|presented| {
                    crate::debug_move::presented_matches_move(presented, *pose)
                }),
                "presented move target",
            ),
            WaitKind::Playing => (
                authority
                    .as_ref()
                    .is_some_and(|world| world.0.phase() == sim::MatchPhase::Playing),
                "match Playing",
            ),
            WaitKind::FinalKillcam => (
                authority.as_ref().is_some_and(|world| {
                    world.0.input_program().is_some_and(|run| {
                        run.final_killcams.iter().any(|cam| {
                            cam.client == run.program.client
                                && cam.target == run.program.client.0 as i32
                                && cam.closed.is_some()
                                && cam.last.0 > cam.start.0
                        })
                    }) && !world
                        .0
                        .script_seats()
                        .iter()
                        .any(|(_, seat)| seat.final_kill)
                }),
                "native final killcam completed",
            ),
            WaitKind::Alive(client, life) => (
                authority
                    .as_ref()
                    .and_then(|world| world.0.client_meta(*client))
                    .is_some_and(|meta| {
                        meta.lifecycle == sim::ClientLifecycle::Alive && meta.life_sequence != *life
                    }),
                "newer life Alive",
            ),
            WaitKind::Ticks(until) => (
                clock
                    .as_ref()
                    .is_some_and(|clock| clock.tick.wrapping_sub(*until) < u32::MAX / 2),
                "authority tick reached",
            ),
            WaitKind::Take(ms) => (
                authority
                    .as_ref()
                    .and_then(|world| world.0.input_program())
                    .and_then(|run| run.start_tick)
                    .zip(clock.as_ref())
                    .is_some_and(|(start, clock)| {
                        u64::from(clock.tick.saturating_sub(start.0)) * 50 >= *ms as u64
                    }),
                "input program time reached",
            ),
            WaitKind::SessionWorld | WaitKind::SessionTorn => {
                (false, "session transaction completed")
            }
        };
        if ready {
            diag::info!(
                Console,
                "{}: {detail} after {:.1}s",
                hold.until.label(),
                hold.elapsed
            );
            dispatch.release();
        } else {
            hold.elapsed += time.delta_secs();
            if !matches!(hold.until, WaitKind::Seconds(_)) && hold.elapsed >= WAIT_TIMEOUT_SECS {
                let kind = hold.until.label();
                abort_script_on_wait_timeout(
                    kind,
                    &format!("waiting for {detail}"),
                    &mut queue,
                    &mut console,
                    capacity,
                );
                dispatch.release();
            } else {
                return;
            }
        }
    }
    if let Some(command) = queue.0.pop_front() {
        if registry.resolve(&command.name).is_none() {
            let message = format!("unknown command `{}`", command.name);
            diag::warn!(Console, "{message}");
            console.echo(message, capacity);
            return;
        }
        let sync = !command.background
            && matches!(
                command.name.as_str(),
                "map"
                    | "map_restart"
                    | "checkpoint_load"
                    | "disconnect"
                    | "demo"
                    | "play"
                    | "spawn"
            );
        if command.background
            && matches!(
                command.name.as_str(),
                "map"
                    | "map_restart"
                    | "checkpoint_load"
                    | "disconnect"
                    | "demo"
                    | "play"
                    | "spawn"
            )
        {
            diag::info!(Console, "{} &: async — FIFO not blocked", command.name);
        }

        if sync {
            match command.name.as_str() {
                "disconnect" => {
                    dispatch.wait(WaitKind::SessionTorn);
                    diag::info!(Console, "disconnect: sync until torn hold");
                }
                "spawn" => {}
                _ => {
                    dispatch.wait(WaitKind::SessionWorld);
                    diag::info!(Console, "{}: sync until scene.spawned", command.name);
                }
            }
        }
        if command.name == "mark" {
            if command.args.len() != 1
                || !command.args[0]
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
                || command.args[0].is_empty()
            {
                console.echo("usage: mark <label> (letters, digits, _, ., -)", capacity);
                return;
            }
            *mark_sequence += 1;
            let ns = diag::process_elapsed_ns();
            let label = &command.args[0];

            let rss = asset_transport::process_resident_bytes()
                .map(|bytes| format!(" rss_mib={}", bytes >> 20))
                .unwrap_or(String::new());
            let heap = diag::process_live_heap_bytes()
                .map(|bytes| format!(" heap_mib={}", bytes >> 20))
                .unwrap_or(String::new());
            let facts = mark_match_facts(
                authority.as_deref(),
                clock.as_deref(),
                presented.as_deref(),
                local.as_deref(),
                adopted.as_deref(),
                client_clock.as_deref(),
            );
            let line = format!(
                "benchmark-mark: pid={} seq={} ns={ns} label={label}{rss}{heap}{facts}",
                std::process::id(),
                *mark_sequence
            );
            perf::instant!("benchmark_mark", "iw4l.frame", |ctx| {
                let (sequence, elapsed_ns): (u64, u64) = (*mark_sequence, ns as u64);
                ctx.arg("label", label);
                ctx.arg("sequence", sequence as i64);
                ctx.arg("elapsed_ns", elapsed_ns as i64);
            });
            diag::info!(Console, "{line}");
            println!("{line}");
            console.echo(line, capacity);
            return;
        }
        if command.name == "wait" {
            match parse_wait_args(&command.args) {
                WaitKind::Ticks(n) => match clock.as_ref() {
                    Some(clock) => dispatch.wait(WaitKind::Ticks(clock.tick.wrapping_add(n))),
                    None => {
                        let message = format!("wait: {n}t needs an authority clock; not holding");
                        diag::warn!(Console, "{message}");
                        console.echo(message, capacity);
                    }
                },
                WaitKind::Seconds(secs) if secs <= 0.0 || !secs.is_finite() => {}
                until => dispatch.wait(until),
            }
            return;
        }
        submitted.write(command);
    }
}

fn mark_match_facts(
    authority: Option<&net::AuthorityWorld>,
    clock: Option<&net::AuthorityClock>,
    presented: Option<&PresentedSnapshot>,
    local: Option<&net::LocalPresentClient>,
    adopted: Option<&net::LastAdoptedSnapshot>,
    client_clock: Option<&net::ClientClock>,
) -> String {
    let Some(authority) = authority else {
        let Some(snapshot) = adopted
            .and_then(net::LastAdoptedSnapshot::next)
            .or_else(|| presented.and_then(PresentedSnapshot::snapshot))
        else {
            return String::new();
        };
        let mut out = format!(
            " tick={} clients={}",
            snapshot.tick.0,
            snapshot.players.len()
        );
        if let Some(presented_tick) = presented
            .and_then(PresentedSnapshot::snapshot)
            .map(|s| s.tick.0)
        {
            out.push_str(&format!(" presented_tick={presented_tick}"));
        }
        if let Some(clock) = client_clock {
            out.push_str(&format!(" clock_debt_ms={:.2}", clock.debt_ms()));
        }
        if let Some(local) = local {
            out.push_str(&format!(" local_id={}", local.0.0));
            if let Some(meta) = snapshot.meta.for_client(local.0) {
                out.push_str(&format!(" local={:?}", meta.lifecycle));
            }
            if let Some((_, ps)) = snapshot.players.iter().find(|(id, _)| *id == local.0) {
                out.push_str(&format!(
                    " origin={:.1},{:.1},{:.1} yaw={:.1}",
                    ps.origin[0], ps.origin[1], ps.origin[2], ps.viewangles[1]
                ));
            }
        }
        return out;
    };
    let board = authority.0.clients_scoreboard();
    let alive = board
        .iter()
        .filter(|(_, m)| m.lifecycle == sim::ClientLifecycle::Alive)
        .count();
    let kills: i32 = board.iter().map(|(_, m)| m.kills).sum();
    let deaths: i32 = board.iter().map(|(_, m)| m.deaths).sum();
    let mut out = format!(
        " tick={} clients={} alive={alive} kills={kills} deaths={deaths}",
        clock.map(|c| c.tick).unwrap_or(0),
        board.len()
    );
    if let Some(local) = local {
        out.push_str(&format!(" local_id={}", local.0.0));
        for (id, meta) in &board {
            out.push_str(&format!(
                " client{}_cmds={} client{}_path={:.1}",
                id.0, meta.input_receipt.applied_cmds, id.0, meta.input_receipt.path_units
            ));
        }
        let meta = authority.0.client_meta(local.0);
        let life = meta
            .map(|m| format!("{:?}", m.lifecycle))
            .unwrap_or_else(|| "absent".into());
        out.push_str(&format!(" local={life}"));
        if let Some(meta) = meta {
            out.push_str(&format!(
                " local_life={} local_deaths={} local_cmds={} local_moving_cmds={} local_path={:.1}",
                meta.life_sequence.0,
                meta.deaths,
                meta.input_receipt.applied_cmds,
                meta.input_receipt.moving_cmds,
                meta.input_receipt.path_units
            ));
        }
        if let Some(ps) = presented.and_then(|p| p.alive_player(local.0)) {
            out.push_str(&format!(
                " origin={:.1},{:.1},{:.1} yaw={:.1}",
                ps.origin[0], ps.origin[1], ps.origin[2], ps.viewangles[1]
            ));
        }
    }
    out
}

fn console_suggestions(state: &ConsoleState, registry: &ConsoleRegistry) -> Vec<String> {
    registry.suggestions(&state.editor.line, state.editor.caret)
}

// Measure, paint and hit-test the same logical-pixel geometry. There are no
// text entities or independently computed widget layouts.
struct ConsoleLayout {
    panel: [f32; 4],
    advance: f32,
    line_height: f32,
    prompt_y: f32,
    prompt_start: usize,
    columns: usize,
    rows: Vec<(usize, String)>,
    log_y: f32,
}

impl ConsoleLayout {
    fn new(
        state: &ConsoleState,
        settings: &ConsoleSettings,
        window: &Window,
        font: &ui::native_ui::NativeUiFont,
    ) -> Self {
        use ui::native_ui::canvas::text_width;
        let width = settings.width.min((window.width() - 24.).max(24.));
        let height = settings.height.min((window.height() - 24.).max(24.));
        let panel = [12., window.height() - 12. - height, width, height];
        let advance = text_width(&font.0, FONT_SIZE, "M").max(1.);
        let line_height = FONT_SIZE * 1.25;
        let columns = ((width - 24.) / advance).floor().max(1.) as usize;
        let prompt_columns = columns.saturating_sub(PROMPT.chars().count()).max(1);
        let prompt_start = state
            .editor
            .caret
            .saturating_sub(prompt_columns.saturating_sub(1));
        let prompt_y = panel[1] + height - 12. - line_height;
        let joined = state.log.join("\n");
        let mut rows = Vec::new();
        let mut start = 0;
        let mut row = String::new();
        let mut n = 0;
        for (i, ch) in joined.chars().enumerate() {
            if ch == '\n' || n == columns {
                rows.push((start, std::mem::take(&mut row)));
                n = 0;
                start = if ch == '\n' { i + 1 } else { i };
            }
            if ch != '\n' {
                row.push(ch);
                n += 1;
            }
        }
        if !joined.is_empty() {
            rows.push((start, row));
        }
        let visible = ((prompt_y - panel[1] - 16.) / line_height).floor().max(0.) as usize;
        if rows.len() > visible {
            rows.drain(..rows.len() - visible);
        }
        let log_y = prompt_y - 4. - rows.len() as f32 * line_height;
        Self {
            panel,
            advance,
            line_height,
            prompt_y,
            prompt_start,
            columns,
            rows,
            log_y,
        }
    }
    fn x(&self) -> f32 {
        self.panel[0] + 12.
    }
    fn prompt_x(&self) -> f32 {
        self.x() + PROMPT.chars().count() as f32 * self.advance
    }
    fn prompt_columns(&self) -> usize {
        self.columns.saturating_sub(PROMPT.chars().count()).max(1)
    }
    fn prompt_hit(&self, x: f32, state: &ConsoleState) -> usize {
        let col = ((x - self.prompt_x()) / self.advance).round().max(0.) as usize;
        (self.prompt_start + col).min(state.editor.line.chars().count())
    }
    fn log_hit(&self, pos: Vec2) -> Option<(usize, usize, usize)> {
        let row = ((pos.y - self.log_y) / self.line_height).floor();
        if self.rows.is_empty() {
            return None;
        }
        let row = (row.max(0.) as usize).min(self.rows.len() - 1);
        let (start, text) = &self.rows[row];
        let end = start + text.chars().count();
        let col = ((pos.x - self.x()) / self.advance).floor().max(0.) as usize;
        Some(((*start + col).min(end), *start, end))
    }
}

fn handle_console_pointer(
    mut state: ResMut<ConsoleState>,
    settings: Res<ConsoleSettings>,
    font: Res<ui::native_ui::NativeUiFont>,
    windows: Option<Res<WindowRuntime>>,
    input: Res<InputFrame>,
    time: Res<Time<Real>>,
    mut clipboard: ResMut<NativeClipboard>,
) {
    let mouse = &input.mouse;
    state.clipboard_write = None;
    state.copy_source = None;
    if !state.open {
        state.prompt_sel_n = 0;
        state.prompt_drag = false;
        clear_scrollback_selection(&mut state);
        return;
    }
    let Some(window) = windows.as_deref().map(|runtime| &runtime.window) else {
        return;
    };
    let layout = ConsoleLayout::new(&state, &settings, window, &font);
    if let Some(pos) = window.cursor_position() {
        if mouse.just_pressed(MouseButton::Left) {
            let now = time.elapsed_secs_f64();
            let close = state
                .click_position
                .is_some_and(|old| old.distance(pos) < 5.);
            state.click_count = if close && now - state.click_time < 0.4 {
                (state.click_count + 1).min(3)
            } else {
                1
            };
            state.click_time = now;
            state.click_position = Some(pos);
            let [x, y, w, h] = layout.panel;
            if pos.x >= x && pos.x < x + w && pos.y >= y && pos.y < y + h {
                if pos.y >= layout.prompt_y {
                    clear_scrollback_selection(&mut state);
                    state.prompt_drag = true;
                    let caret = layout.prompt_hit(pos.x, &state);
                    state.editor.move_to(caret, false);
                    state.editor.anchor = Some(caret);
                    if state.click_count >= 2 {
                        let (lo, hi) = if state.click_count >= 3 {
                            (0, state.editor.line.chars().count())
                        } else {
                            crate::input::word_bounds(&state.editor.line, caret)
                        };
                        state.editor.move_to(lo, false);
                        state.editor.move_to(hi, true);
                    }
                } else if let Some((ch, start, end)) = layout.log_hit(pos) {
                    state.editor.anchor = None;
                    state.scroll_gesture = true;
                    let (lo, hi) = match state.click_count {
                        2 => crate::input::word_bounds(&state.log.join("\n"), ch),
                        3 => (start, end),
                        _ => (ch, ch),
                    };
                    state.scroll_anchor = Some(lo);
                    state.scroll_focus = hi;
                    state.last_hit_x = Some(pos.x - layout.x());
                    state.last_hit_y = Some(pos.y - layout.log_y);
                    state.last_hit_char = Some(ch);
                }
            }
        } else if mouse.pressed(MouseButton::Left)
            && state
                .click_position
                .is_some_and(|old| old.distance(pos) >= 2.)
        {
            if state.prompt_drag {
                let caret = layout.prompt_hit(pos.x, &state);
                state.editor.move_to(caret, true);
            } else if state.scroll_gesture
                && let Some((ch, _, _)) = layout.log_hit(pos)
            {
                state.scroll_focus = ch;
                state.last_hit_x = Some(pos.x - layout.x());
                state.last_hit_y = Some(pos.y - layout.log_y);
                state.last_hit_char = Some(ch);
            }
        }
    }
    state.prompt_sel_n = state.editor.selection().map_or(0, |(lo, hi)| hi - lo);
    state.scroll_sel_n = state
        .scroll_anchor
        .map_or(0, |a| a.abs_diff(state.scroll_focus));
    if mouse.just_released(MouseButton::Left) {
        let selected = if state.scroll_gesture {
            state.scroll_anchor.map(|a| {
                crate::input::slice_char_range(&state.log.join("\n"), a, state.scroll_focus)
                    .to_owned()
            })
        } else if state.prompt_drag {
            state.editor.selected_text().map(str::to_owned)
        } else {
            None
        };
        let source = if state.scroll_gesture {
            "scroll"
        } else {
            "prompt"
        };
        state.scroll_gesture = false;
        state.prompt_drag = false;
        let result = crate::input::copy_prompt_selection(selected.as_deref(), |text| {
            clipboard.set_text(text).map_err(|e| e.to_string())
        });
        match &result {
            crate::input::PromptCopy::Copied => {
                state.clipboard_write = Some(true);
                state.copy_source = Some(source);
            }
            crate::input::PromptCopy::Failed(_) => {
                state.clipboard_write = Some(false);
                state.copy_source = Some(source);
            }
            _ => {}
        }
        if let Some(line) = crate::input::copy_prompt_echo(&result) {
            state.echo(line, settings.log_capacity);
        }
    }
}

fn rgba(color: Rgba) -> [f32; 4] {
    color.srgb_array()
}

fn update_console_ui(
    state: Res<ConsoleState>,
    settings: Res<ConsoleSettings>,
    registry: Res<ConsoleRegistry>,
    font: Res<ui::native_ui::NativeUiFont>,
    windows: Option<Res<WindowRuntime>>,
    mut ui: ResMut<ui::native_ui::NativeUi>,
) {
    use ui::native_ui::canvas::Canvas;
    let Some(window) = windows.as_deref().map(|runtime| &runtime.window) else {
        ui.set(ui::native_ui::UiCanvasSlot::Console, None);
        return;
    };
    if !state.open {
        ui.set(ui::native_ui::UiCanvasSlot::Console, None);
        return;
    }
    let layout = ConsoleLayout::new(&state, &settings, window, &font);
    let mut canvas = Canvas::new(window.width(), window.height());
    canvas.rect(layout.panel, rgba(COLOR_PANEL));
    let selection = [0.35, 0.55, 0.85, 0.45];
    let x = layout.x();
    for (i, (start, text)) in layout.rows.iter().enumerate() {
        let y = layout.log_y + i as f32 * layout.line_height;
        if let Some(anchor) = state.scroll_anchor {
            let (lo, hi) = crate::input::ordered_char_range(anchor, state.scroll_focus);
            let end = start + text.chars().count();
            let from = lo.max(*start);
            let to = hi.min(end);
            if from < to {
                canvas.rect(
                    [
                        x + (from - start) as f32 * layout.advance,
                        y,
                        (to - from) as f32 * layout.advance,
                        layout.line_height,
                    ],
                    selection,
                );
            }
        }
        canvas.text([x, y], FONT_SIZE, rgba(COLOR_BODY), text);
    }
    canvas.text([x, layout.prompt_y], FONT_SIZE, rgba(COLOR_BODY), PROMPT);
    let start = layout.prompt_start;
    let end = start + layout.prompt_columns();
    if let Some((lo, hi)) = state.editor.selection() {
        let from = lo.max(start);
        let to = hi.min(end);
        if from < to {
            canvas.rect(
                [
                    layout.prompt_x() + (from - start) as f32 * layout.advance,
                    layout.prompt_y,
                    (to - from) as f32 * layout.advance,
                    layout.line_height,
                ],
                selection,
            );
        }
    }
    let prompt: String = state
        .editor
        .line
        .chars()
        .skip(start)
        .take(layout.prompt_columns())
        .collect();
    canvas.text(
        [layout.prompt_x(), layout.prompt_y],
        FONT_SIZE,
        rgba(COLOR_BODY),
        prompt,
    );
    canvas.rect(
        [
            layout.prompt_x() + (state.editor.caret - start) as f32 * layout.advance,
            layout.prompt_y,
            1.,
            layout.line_height,
        ],
        rgba(COLOR_BODY),
    );
    let suggestions = console_suggestions(&state, &registry);
    let (token_start, _, token) = state.editor.token_at_caret();
    let indent = PROMPT.chars().count() + token_start.saturating_sub(start);
    let spans = suggestion_spans(&suggestions, state.editor.selected, &token, indent);
    if !spans.is_empty() {
        let rows = 1 + spans
            .iter()
            .map(|span| span.text.matches('\n').count())
            .sum::<usize>();
        let mut y = layout.prompt_y - 4. - rows as f32 * layout.line_height;
        let mut col = 0usize;
        canvas.rect(
            [
                x,
                y,
                layout.panel[2] - 24.,
                rows as f32 * layout.line_height,
            ],
            rgba(COLOR_SUGGEST_BG),
        );
        for span in spans {
            let color = match span.tone {
                SuggestTone::Indent | SuggestTone::Ellipsis | SuggestTone::RestMuted => {
                    COLOR_REST_MUTED
                }
                SuggestTone::Matched => COLOR_MATCHED,
                SuggestTone::RestSelected => COLOR_REST_SELECTED,
            };
            for (i, line) in span.text.split('\n').enumerate() {
                if i > 0 {
                    y += layout.line_height;
                    col = 0;
                }
                let text: String = line
                    .chars()
                    .take(layout.columns.saturating_sub(col))
                    .collect();
                if !text.is_empty() {
                    canvas.text(
                        [x + layout.advance * col as f32, y],
                        FONT_SIZE,
                        rgba(color),
                        &text,
                    );
                }
                col += text.chars().count();
            }
        }
    }
    ui.set(ui::native_ui::UiCanvasSlot::Console, Some(std::sync::Arc::new(canvas)));
}
