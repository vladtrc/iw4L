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

#[derive(Clone, Debug)]
pub struct KeyboardInput {
    pub key_code: Option<KeyCode>,
    pub logical_key: Key,
    pub state: ButtonState,
    pub text: Option<String>,
    pub repeat: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct MouseButtonInput {
    pub button: MouseButton,
    pub state: ButtonState,
}

#[derive(Clone, Copy, Debug)]
pub struct MouseMotion {
    pub delta: Vec2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseScrollUnit {
    Line,
    Pixel,
}

#[derive(Clone, Copy, Debug)]
pub struct MouseWheel {
    pub unit: MouseScrollUnit,
    pub x: f32,
    pub y: f32,
    pub phase: TouchPhase,
}

#[derive(Clone, Debug)]
pub enum InputEvent {
    Keyboard(KeyboardInput),
    MouseButton(MouseButtonInput),
    MouseMotion(MouseMotion),
    MouseWheel(MouseWheel),
    Focus(bool),
    CursorEntered,
}

#[derive(Clone, Default, Debug)]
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

#[derive(Default, Debug)]
pub struct InputEvents {
    pub keyboard: Vec<KeyboardInput>,
    pub buttons: Vec<MouseButtonInput>,
    pub motion: Vec<MouseMotion>,
    pub wheel: Vec<MouseWheel>,
    pub focus: Vec<bool>,
    pub cursor_entered: bool,
}

#[derive(Default)]
pub struct KeyResetRequest(pub bool);

#[derive(Default)]
pub struct InputRuntime {
    frame: InputFrame,
    pending: Vec<InputEvent>,
}

impl InputRuntime {
    pub fn push(&mut self, event: InputEvent) {
        self.pending.push(event);
    }

    pub fn reset_physical_keys(&mut self) {
        self.frame.keys.reset_all();
    }

    pub fn advance(&mut self, events: &mut InputEvents) -> &InputFrame {
        self.frame.begin_frame();
        events.keyboard.clear();
        events.buttons.clear();
        events.motion.clear();
        events.wheel.clear();
        events.focus.clear();
        events.cursor_entered = false;
        let mut focus_lost = false;
        for event in self.pending.drain(..) {
            match event {
                InputEvent::Keyboard(event) => {
                    self.frame.keyboard(&event);
                    events.keyboard.push(event);
                }
                InputEvent::MouseButton(event) => {
                    self.frame.mouse_button(event);
                    events.buttons.push(event);
                }
                InputEvent::MouseMotion(event) => {
                    self.frame.mouse_motion(event);
                    events.motion.push(event);
                }
                InputEvent::MouseWheel(event) => events.wheel.push(event),
                InputEvent::Focus(focused) => {
                    focus_lost |= !focused;
                    events.focus.push(focused);
                }
                InputEvent::CursorEntered => events.cursor_entered = true,
            }
        }
        if focus_lost {
            self.frame.focus_lost();
        }
        &self.frame
    }
}

pub fn publish_input(frame: &mut crate::FrameState, runtime: &mut InputRuntime) {
    if std::mem::take(&mut frame.key_reset.0) {
        runtime.reset_physical_keys();
    }
    let next = runtime.advance(&mut frame.input_events);
    frame.input_frame = next.clone();
}
