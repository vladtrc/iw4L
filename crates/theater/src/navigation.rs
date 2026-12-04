use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_math::prelude::*;
use bevy_time::prelude::*;
use frame::controller::{Gamepad, GamepadButton, Gamepads};
use frame::input::{InputFrame, KeyCode, MouseButton};
use frame::window::{Window, WindowRuntime};

use crate::browser::{Browser, BrowserButton};
use crate::editor::{EditorAction, EditorView, TheaterState};

#[derive(Default)]
struct Navigation {
    repeat: Option<(IVec2, f32)>,
}

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct TheaterNavigation;

pub(crate) fn register(app: &mut App) {
    app.add_systems(
        Update,
        navigate
            .in_set(frame::ClientSet::Ui)
            .in_set(TheaterNavigation),
    );
}

#[derive(bevy_ecs::system::SystemParam)]
struct TheaterNavigationInput<'w> {
    frame: Res<'w, InputFrame>,
    pads: Res<'w, Gamepads>,
    active: Res<'w, frame::ActivePad>,
    devices: Res<'w, frame::InputDevices>,
    console: Res<'w, console::ConsoleState>,
    overlay: Res<'w, frame::UiOverlayInput>,
    windows: Option<Res<'w, WindowRuntime>>,
}

impl TheaterNavigationInput<'_> {
    fn blocked(&self) -> bool {
        !self.overlay.0 || !self.devices.focused || self.console.open
    }

    fn pad(&self) -> Option<&Gamepad> {
        self.active.0.and_then(|entity| self.pads.get(entity))
    }
}

fn navigate(
    input: TheaterNavigationInput,
    time: Res<Time>,
    mut browser: ResMut<Browser>,
    mut editor: ResMut<TheaterState>,
    mut view: ResMut<EditorView>,
    mut nav: Local<Navigation>,
) {
    if input.blocked() {
        nav.repeat = None;
        return;
    }
    let pad = input.pad();
    if !browser.open {
        if input.frame.keys.just_pressed(KeyCode::Escape)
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
    } else if input.frame.keys.just_pressed(KeyCode::Escape)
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
    let now = time.elapsed_secs();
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
            if input.frame.keys.just_pressed(key) {
                direction = vector;
            }
        }
    }
    let tab = input.frame.keys.just_pressed(KeyCode::Tab).then(|| {
        input.frame.keys.pressed(KeyCode::ShiftLeft)
            || input.frame.keys.pressed(KeyCode::ShiftRight)
    });
    let cursor = input
        .windows
        .as_deref()
        .map(|runtime| &runtime.window)
        .and_then(Window::cursor_position);
    let click = input.frame.mouse.just_pressed(MouseButton::Left);
    let activate = input.frame.keys.just_pressed(KeyCode::Enter)
        || pad.is_some_and(|p| p.just_pressed(GamepadButton::South));
    if browser.open {
        browser.navigate(direction, tab, cursor, click, activate);
    } else {
        view.navigate(&mut editor, direction, tab, cursor, click, activate);
    }
}
