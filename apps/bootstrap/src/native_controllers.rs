use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use frame::controller::{
    GamepadAxis, GamepadButton, GamepadEvent, GamepadRumbleRequest, Gamepads, PadId, RumbleQueue,
};
use gilrs::{EventType, Filter, Gilrs, GilrsBuilder, ev::filter::axis_dpad_to_button, ff};
use std::{collections::HashMap, time::Instant};

pub(crate) struct NativeControllers {
    backend: Option<Gilrs>,
    effects: HashMap<PadId, Vec<(Instant, ff::Effect)>>,
    initial: bool,
}

impl NativeControllers {
    pub fn new() -> Self {
        let backend = match GilrsBuilder::new()
            .with_default_filters(false)
            .set_update_state(false)
            .build()
        {
            Ok(backend) => Some(backend),
            Err(error) => {
                diag::warn!(Launch, "native controller initialization: {error}");
                None
            }
        };
        Self {
            backend,
            effects: HashMap::new(),
            initial: true,
        }
    }

    pub fn poll(&mut self, world: &mut World) {
        let mut pads = world.resource_mut::<Gamepads>();
        pads.begin_frame();
        let Some(backend) = &mut self.backend else {
            return;
        };
        if self.initial {
            for (id, _) in backend.gamepads() {
                pads.apply(GamepadEvent::Connection {
                    id: PadId(id.into()),
                    connected: true,
                });
            }
            self.initial = false;
        }
        while let Some(event) = backend
            .next_event()
            .filter_ev(&axis_dpad_to_button, backend)
        {
            backend.update(&event);
            let id = PadId(event.id.into());
            match event.event {
                EventType::Connected => pads.apply(GamepadEvent::Connection {
                    id,
                    connected: true,
                }),
                EventType::Disconnected => {
                    self.effects.remove(&id);
                    pads.apply(GamepadEvent::Connection {
                        id,
                        connected: false,
                    });
                }
                EventType::ButtonChanged(button, value, code) => pads.apply(GamepadEvent::Button {
                    id,
                    button: convert_button(button, code),
                    value,
                }),
                EventType::AxisChanged(axis, value, code) => {
                    if let Some(axis) = convert_axis(axis, code) {
                        pads.apply(GamepadEvent::Axis { id, axis, value });
                    }
                }
                _ => {}
            }
        }
        backend.inc();
    }

    pub fn flush_rumble(&mut self, world: &mut World) {
        let requests = world.resource_mut::<RumbleQueue>().take();
        let now = Instant::now();
        self.effects.retain(|_, effects| {
            effects.retain(|(deadline, _)| *deadline > now);
            !effects.is_empty()
        });
        let Some(backend) = &mut self.backend else {
            return;
        };
        for request in requests {
            match request {
                GamepadRumbleRequest::Stop { gamepad } => {
                    self.effects.remove(&gamepad);
                }
                GamepadRumbleRequest::Add {
                    gamepad,
                    duration,
                    intensity,
                } => {
                    let Some(id) = backend
                        .gamepads()
                        .find_map(|(id, _)| (PadId(id.into()) == gamepad).then_some(id))
                    else {
                        continue;
                    };
                    let mut builder = ff::EffectBuilder::new();
                    let magnitude = |value: f32| (value.clamp(0.0, 1.0) * u16::MAX as f32) as u16;
                    let strong = magnitude(intensity.strong_motor);
                    let weak = magnitude(intensity.weak_motor);
                    if duration.is_zero() || strong == 0 && weak == 0 {
                        continue;
                    }
                    let schedule = ff::Replay {
                        play_for: duration.into(),
                        ..Default::default()
                    };
                    if strong != 0 {
                        builder.add_effect(ff::BaseEffect {
                            kind: ff::BaseEffectType::Strong { magnitude: strong },
                            scheduling: schedule,
                            ..Default::default()
                        });
                    }
                    if weak != 0 {
                        builder.add_effect(ff::BaseEffect {
                            kind: ff::BaseEffectType::Weak { magnitude: weak },
                            scheduling: schedule,
                            ..Default::default()
                        });
                    }
                    let result = builder
                        .gamepads(&[id])
                        .repeat(ff::Repeat::For(duration.into()))
                        .finish(backend);
                    match result {
                        Ok(effect) if effect.play().is_ok() => self
                            .effects
                            .entry(gamepad)
                            .or_default()
                            .push((now + duration, effect)),
                        _ => {}
                    }
                }
            }
        }
    }

    pub fn stop_all(&mut self) {
        self.effects.clear();
    }
}

fn convert_button(button: gilrs::Button, code: gilrs::ev::Code) -> GamepadButton {
    use gilrs::Button::*;
    match button {
        South => GamepadButton::South,
        East => GamepadButton::East,
        North => GamepadButton::North,
        West => GamepadButton::West,
        C => GamepadButton::C,
        Z => GamepadButton::Z,
        LeftTrigger => GamepadButton::LeftTrigger,
        LeftTrigger2 => GamepadButton::LeftTrigger2,
        RightTrigger => GamepadButton::RightTrigger,
        RightTrigger2 => GamepadButton::RightTrigger2,
        Select => GamepadButton::Select,
        Start => GamepadButton::Start,
        Mode => GamepadButton::Mode,
        LeftThumb => GamepadButton::LeftThumb,
        RightThumb => GamepadButton::RightThumb,
        DPadUp => GamepadButton::DPadUp,
        DPadDown => GamepadButton::DPadDown,
        DPadLeft => GamepadButton::DPadLeft,
        DPadRight => GamepadButton::DPadRight,
        Unknown => GamepadButton::Other(code.into_u32()),
    }
}

fn convert_axis(axis: gilrs::Axis, code: gilrs::ev::Code) -> Option<GamepadAxis> {
    use gilrs::Axis::*;
    Some(match axis {
        LeftStickX => GamepadAxis::LeftStickX,
        LeftStickY => GamepadAxis::LeftStickY,
        RightStickX => GamepadAxis::RightStickX,
        RightStickY => GamepadAxis::RightStickY,
        LeftZ => GamepadAxis::LeftZ,
        RightZ => GamepadAxis::RightZ,
        DPadX | DPadY => return None,
        Unknown => GamepadAxis::Other(code.into_u32()),
    })
}
