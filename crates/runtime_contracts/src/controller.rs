use crate::input::{ButtonState, Buttons};
use glam::Vec2;
use std::{collections::HashMap, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PadId(pub usize);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GamepadButton {
    South,
    East,
    North,
    West,
    C,
    Z,
    LeftTrigger,
    LeftTrigger2,
    RightTrigger,
    RightTrigger2,
    Select,
    Start,
    Mode,
    LeftThumb,
    RightThumb,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    Other(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GamepadAxis {
    LeftStickX,
    LeftStickY,
    LeftZ,
    RightStickX,
    RightStickY,
    RightZ,
    Other(u32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GamepadEvent {
    Connection {
        id: PadId,
        connected: bool,
    },
    Button {
        id: PadId,
        button: GamepadButton,
        value: f32,
    },
    Axis {
        id: PadId,
        axis: GamepadAxis,
        value: f32,
    },
}

#[derive(Default, Debug)]
pub struct Gamepad {
    axes: HashMap<GamepadAxis, f32>,
    buttons: Buttons<GamepadButton>,
}

impl Gamepad {
    pub fn get(&self, axis: GamepadAxis) -> Option<f32> {
        self.axes.get(&axis).copied()
    }
    pub fn left_stick(&self) -> Vec2 {
        Vec2::new(
            self.get(GamepadAxis::LeftStickX).unwrap_or(0.0),
            self.get(GamepadAxis::LeftStickY).unwrap_or(0.0),
        )
    }
    pub fn right_stick(&self) -> Vec2 {
        Vec2::new(
            self.get(GamepadAxis::RightStickX).unwrap_or(0.0),
            self.get(GamepadAxis::RightStickY).unwrap_or(0.0),
        )
    }
    pub fn pressed(&self, button: GamepadButton) -> bool {
        self.buttons.pressed(button)
    }
    pub fn just_pressed(&self, button: GamepadButton) -> bool {
        self.buttons.just_pressed(button)
    }
    pub fn just_released(&self, button: GamepadButton) -> bool {
        self.buttons.just_released(button)
    }
    pub fn any_just_pressed(&self, buttons: impl IntoIterator<Item = GamepadButton>) -> bool {
        self.buttons.any_just_pressed(buttons)
    }
    pub fn get_just_pressed(&self) -> impl Iterator<Item = &GamepadButton> {
        self.buttons.get_just_pressed()
    }

    fn apply_button(&mut self, button: GamepadButton, value: f32) {
        // Hysteresis prevents a half-depressed analog trigger from flickering.
        if value >= 0.75 {
            self.buttons.apply(button, ButtonState::Pressed);
        } else if value <= 0.65 {
            self.buttons.apply(button, ButtonState::Released);
        }
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug)]
pub struct Gamepads {
    pads: HashMap<PadId, Gamepad>,
    events: Vec<GamepadEvent>,
}

impl Gamepads {
    pub fn get(&self, id: PadId) -> Option<&Gamepad> {
        self.pads.get(&id)
    }
    pub fn contains(&self, id: PadId) -> bool {
        self.pads.contains_key(&id)
    }
    pub fn iter(&self) -> impl Iterator<Item = &Gamepad> {
        self.pads.values()
    }
    pub fn ids(&self) -> impl Iterator<Item = PadId> + '_ {
        self.pads.keys().copied()
    }
    pub fn events(&self) -> &[GamepadEvent] {
        &self.events
    }

    pub fn begin_frame(&mut self) {
        self.events.clear();
        for pad in self.pads.values_mut() {
            pad.buttons.begin_frame();
        }
    }

    pub fn apply(&mut self, event: GamepadEvent) {
        match event {
            GamepadEvent::Connection {
                id,
                connected: true,
            } => {
                self.pads.entry(id).or_default();
            }
            GamepadEvent::Connection {
                id,
                connected: false,
            } => {
                self.pads.remove(&id);
            }
            GamepadEvent::Button { id, button, value } => {
                let Some(pad) = self.pads.get_mut(&id) else {
                    return;
                };
                if !value.is_finite() {
                    return;
                }
                pad.apply_button(button, value.clamp(0.0, 1.0));
            }
            GamepadEvent::Axis { id, axis, value } => {
                let Some(pad) = self.pads.get_mut(&id) else {
                    return;
                };
                if !value.is_finite() {
                    return;
                }
                pad.axes.insert(axis, value.clamp(-1.0, 1.0));
            }
        }
        self.events.push(event);
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GamepadRumbleIntensity {
    pub strong_motor: f32,
    pub weak_motor: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum GamepadRumbleRequest {
    Add {
        gamepad: PadId,
        duration: Duration,
        intensity: GamepadRumbleIntensity,
    },
    Stop {
        gamepad: PadId,
    },
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default)]
pub struct RumbleQueue(Vec<GamepadRumbleRequest>);

impl RumbleQueue {
    pub fn push(&mut self, request: GamepadRumbleRequest) {
        self.0.push(request);
    }
    pub fn take(&mut self) -> Vec<GamepadRumbleRequest> {
        std::mem::take(&mut self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn controller_identity_and_trigger_edges_are_owned() {
        let mut pads = Gamepads::default();
        let id = PadId(13);
        pads.apply(GamepadEvent::Connection {
            id,
            connected: true,
        });
        let button = |value| GamepadEvent::Button {
            id,
            button: GamepadButton::RightTrigger2,
            value,
        };
        pads.apply(button(0.8));
        assert!(
            pads.get(id)
                .unwrap()
                .just_pressed(GamepadButton::RightTrigger2)
        );
        pads.begin_frame();
        pads.apply(button(0.7));
        assert!(pads.get(id).unwrap().pressed(GamepadButton::RightTrigger2));
        assert!(
            !pads
                .get(id)
                .unwrap()
                .just_pressed(GamepadButton::RightTrigger2)
        );
        pads.apply(button(0.6));
        assert!(
            pads.get(id)
                .unwrap()
                .just_released(GamepadButton::RightTrigger2)
        );
        pads.apply(GamepadEvent::Axis {
            id,
            axis: GamepadAxis::LeftStickX,
            value: 0.5,
        });
        assert_eq!(pads.get(id).unwrap().left_stick(), Vec2::new(0.5, 0.0));
        pads.apply(GamepadEvent::Connection {
            id,
            connected: false,
        });
        assert!(!pads.contains(id));
        pads.apply(button(1.0));
        assert!(!pads.contains(id));
    }
}
