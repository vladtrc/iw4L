use frame::FrameState;
use frame::controller::{Gamepad, GamepadButton};
use frame::input::{KeyCode, MouseButton};
use frame::window::Window;
use glam::prelude::*;

use crate::browser::{Browser, BrowserButton};
use crate::editor::{EditorAction, EditorState, EditorView};

#[derive(Default)]
pub(crate) struct Navigation {
    repeat: Option<(IVec2, f32)>,
}

pub(crate) fn navigate(
    frame: &FrameState,
    console_open: bool,
    browser: &mut Browser,
    editor: &mut EditorState,
    view: &mut EditorView,
    nav: &mut Navigation,
) {
    let blocked = !frame.ui_overlay_input.0 || !frame.input_devices.focused || console_open;
    if blocked {
        nav.repeat = None;
        return;
    }
    let pad = frame.active_pad.0.and_then(|id| frame.gamepads.get(id));
    if !browser.open {
        if frame.input_frame.keys.just_pressed(KeyCode::Escape)
            || pad.is_some_and(|p| p.just_pressed(GamepadButton::East))
        {
            editor.actions.push(EditorAction::Exit);
            return;
        }
        if let Some(pad) = pad {
            for (button, action) in [
                (GamepadButton::Start, EditorAction::Controls),
                (GamepadButton::Select, EditorAction::Tools),
                (GamepadButton::North, EditorAction::Hud),
                (GamepadButton::West, EditorAction::Pause),
                (GamepadButton::LeftTrigger, EditorAction::Player(false)),
                (GamepadButton::RightTrigger, EditorAction::Player(true)),
                (GamepadButton::LeftTrigger2, EditorAction::Event(false)),
                (GamepadButton::RightTrigger2, EditorAction::Event(true)),
            ] {
                if pad.just_pressed(button) {
                    editor.actions.push(action);
                }
            }
        }
    } else if frame.input_frame.keys.just_pressed(KeyCode::Escape)
        || pad.is_some_and(|p| {
            p.just_pressed(GamepadButton::East) || p.just_pressed(GamepadButton::Start)
        })
    {
        browser.actions.push(BrowserButton::Back);
        return;
    }
    let stick = pad.map_or(Vec2::ZERO, Gamepad::left_stick);
    let held = |button| pad.is_some_and(|p| p.pressed(button));
    let direction = if held(GamepadButton::DPadUp) || stick.y > 0.6 {
        IVec2::NEG_Y
    } else if held(GamepadButton::DPadDown) || stick.y < -0.6 {
        IVec2::Y
    } else if held(GamepadButton::DPadLeft) || stick.x < -0.6 {
        IVec2::NEG_X
    } else if held(GamepadButton::DPadRight) || stick.x > 0.6 {
        IVec2::X
    } else {
        IVec2::ZERO
    };
    let now = frame.time.elapsed_secs();
    let fire = if direction == IVec2::ZERO {
        nav.repeat = None;
        false
    } else if let Some((held, next)) = nav.repeat.filter(|(held, _)| *held == direction) {
        if now >= next {
            nav.repeat = Some((held, now + 0.12));
            true
        } else {
            false
        }
    } else {
        nav.repeat = Some((direction, now + 0.4));
        true
    };
    let mut direction = if fire {
        direction.as_vec2()
    } else {
        Vec2::ZERO
    };
    if browser.open {
        for (key, vector) in [
            (KeyCode::ArrowUp, Vec2::NEG_Y),
            (KeyCode::ArrowDown, Vec2::Y),
            (KeyCode::ArrowLeft, Vec2::NEG_X),
            (KeyCode::ArrowRight, Vec2::X),
        ] {
            if frame.input_frame.keys.just_pressed(key) {
                direction = vector;
            }
        }
    }
    let tab = frame.input_frame.keys.just_pressed(KeyCode::Tab).then(|| {
        frame.input_frame.keys.pressed(KeyCode::ShiftLeft)
            || frame.input_frame.keys.pressed(KeyCode::ShiftRight)
    });
    let cursor = frame
        .window
        .as_ref()
        .map(|runtime| &runtime.window)
        .and_then(Window::cursor_position);
    let click = frame.input_frame.mouse.just_pressed(MouseButton::Left);
    let activate = frame.input_frame.keys.just_pressed(KeyCode::Enter)
        || pad.is_some_and(|p| p.just_pressed(GamepadButton::South));
    if browser.open {
        browser.navigate(direction, tab, cursor, click, activate);
    } else {
        view.navigate(editor, direction, tab, cursor, click, activate);
    }
}
