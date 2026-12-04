use glam::Vec2;
pub use winit::event::{ElementState as ButtonState, MouseButton, TouchPhase};
pub use winit::keyboard::{Key, KeyCode, NamedKey};

#[derive(Clone, Debug)]
pub struct Buttons<T> {
    down: Vec<T>,
    pressed: Vec<T>,
    released: Vec<T>,
}

impl<T> Default for Buttons<T> {
    fn default() -> Self {
        Self {
            down: Vec::new(),
            pressed: Vec::new(),
            released: Vec::new(),
        }
    }
}

impl<T: Clone + Eq> Buttons<T> {
    pub fn pressed(&self, button: T) -> bool {
        self.down.contains(&button)
    }
    pub fn just_pressed(&self, button: T) -> bool {
        self.pressed.contains(&button)
    }
    pub fn just_released(&self, button: T) -> bool {
        self.released.contains(&button)
    }
    pub fn any_just_pressed(&self, buttons: impl IntoIterator<Item = T>) -> bool {
        buttons.into_iter().any(|button| self.just_pressed(button))
    }
    pub fn get_just_pressed(&self) -> impl Iterator<Item = &T> {
        self.pressed.iter()
    }

    pub fn apply(&mut self, button: T, state: ButtonState) {
        match state {
            ButtonState::Pressed if !self.down.contains(&button) => {
                self.down.push(button.clone());
                if !self.pressed.contains(&button) {
                    self.pressed.push(button);
                }
            }
            ButtonState::Released => {
                if let Some(index) = self.down.iter().position(|value| *value == button) {
                    self.down.swap_remove(index);
                    if !self.released.contains(&button) {
                        self.released.push(button);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn begin_frame(&mut self) {
        self.pressed.clear();
        self.released.clear();
    }

    pub fn release_all(&mut self) {
        for button in self.down.drain(..) {
            if !self.released.contains(&button) {
                self.released.push(button);
            }
        }
    }

    pub fn reset_all(&mut self) {
        self.down.clear();
        self.begin_frame();
    }
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Debug)]
pub struct KeyboardInput {
    pub key_code: Option<KeyCode>,
    pub logical_key: Key,
    pub state: ButtonState,
    pub text: Option<String>,
    pub repeat: bool,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Copy, Debug)]
pub struct FocusLost;

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Copy, Debug)]
pub struct MouseButtonInput {
    pub button: MouseButton,
    pub state: ButtonState,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Copy, Debug)]
pub struct MouseMotion {
    pub delta: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseScrollUnit {
    Line,
    Pixel,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Message))]
#[derive(Clone, Copy, Debug)]
pub struct MouseWheel {
    pub unit: MouseScrollUnit,
    pub x: f32,
    pub y: f32,
    pub phase: TouchPhase,
}

#[cfg_attr(feature = "bevy-compat", derive(bevy_ecs::prelude::Resource))]
#[derive(Default, Debug)]
pub struct InputFrame {
    pub keys: Buttons<KeyCode>,
    pub logical: Buttons<Key>,
    pub mouse: Buttons<MouseButton>,
    pub motion: Vec2,
}

impl InputFrame {
    pub fn begin_frame(&mut self) {
        self.keys.begin_frame();
        self.logical.begin_frame();
        self.mouse.begin_frame();
        self.motion = Vec2::ZERO;
    }
    pub fn keyboard(&mut self, event: &KeyboardInput) {
        if let Some(key) = event.key_code {
            self.keys.apply(key, event.state);
        }
        self.logical.apply(event.logical_key.clone(), event.state);
    }
    pub fn mouse_button(&mut self, event: MouseButtonInput) {
        self.mouse.apply(event.button, event.state);
    }
    pub fn mouse_motion(&mut self, event: MouseMotion) {
        self.motion += event.delta;
    }
    pub fn focus_lost(&mut self) {
        self.keys.release_all();
        self.logical.release_all();
        self.mouse.release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_repeat_and_focus_are_frame_owned() {
        let mut frame = InputFrame::default();
        let event = KeyboardInput {
            key_code: Some(KeyCode::KeyQ),
            logical_key: Key::Character("й".into()),
            state: ButtonState::Pressed,
            text: Some("й".into()),
            repeat: false,
        };
        frame.keyboard(&event);
        frame.keyboard(&event);
        assert!(frame.keys.pressed(KeyCode::KeyQ));
        assert_eq!(frame.keys.get_just_pressed().count(), 1);
        assert!(frame.logical.pressed(Key::Character("й".into())));
        frame.begin_frame();
        assert!(!frame.keys.just_pressed(KeyCode::KeyQ));
        frame.keyboard(&KeyboardInput {
            repeat: true,
            ..event.clone()
        });
        assert!(!frame.keys.just_pressed(KeyCode::KeyQ));
        frame.mouse_motion(MouseMotion {
            delta: Vec2::new(1.0, 2.0),
        });
        frame.mouse_motion(MouseMotion {
            delta: Vec2::new(3.0, -1.0),
        });
        assert_eq!(frame.motion, Vec2::new(4.0, 1.0));
        frame.mouse_button(MouseButtonInput {
            button: MouseButton::Left,
            state: ButtonState::Pressed,
        });
        frame.focus_lost();
        assert!(!frame.keys.pressed(KeyCode::KeyQ));
        assert!(frame.keys.just_released(KeyCode::KeyQ));
        assert!(frame.logical.just_released(Key::Character("й".into())));
        assert!(frame.mouse.just_released(MouseButton::Left));
        frame.begin_frame();
        assert_eq!(frame.motion, Vec2::ZERO);
        assert!(!frame.keys.just_released(KeyCode::KeyQ));
    }

    #[test]
    fn text_only_does_not_assign_a_physical_key() {
        let mut frame = InputFrame::default();
        frame.keyboard(&KeyboardInput {
            key_code: None,
            logical_key: Key::Character("x".into()),
            state: ButtonState::Pressed,
            text: Some("x".into()),
            repeat: false,
        });
        assert_eq!(frame.keys.get_just_pressed().count(), 0);
        assert!(frame.logical.just_pressed(Key::Character("x".into())));
    }
}
