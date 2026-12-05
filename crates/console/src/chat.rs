use crate::{BindButton, ConsoleCommand, ConsoleDomain};
use frame::FrameState;
use frame::input::{ButtonState, KeyCode};

#[derive(Default)]
pub(crate) struct ChatState {
    pub open: bool,
    team_only: bool,
    line: String,
    caret: usize,
    captured: bool,
    error: Option<String>,
    recent: std::collections::VecDeque<(f64, String, String, i32)>,
}

impl ChatState {
    pub fn captures_input(&self) -> bool {
        self.open || self.captured
    }
    fn begin(&mut self, team_only: bool) {
        self.open = true;
        self.team_only = team_only;
        self.line.clear();
        self.caret = 0;
        self.captured = true;
        self.error = None;
    }
}

pub(crate) fn run_chat_commands_and_display(
    cmds: &[ConsoleCommand],
    frame: &FrameState,
    net: &mut net::NetState,
    session: &session::SessionState,
    replay: &replay::ReplayState,
    ui: &mut ui::UiState,
    console: &mut ConsoleDomain,
) {
    commands(cmds, frame, net, replay, console);
    display(frame, net, session, ui, console);
}

fn submit(state: &mut ChatState, net: &mut net::NetState) {
    if !state.line.trim().is_empty()
        && let Err(error) = net.action_inbox.push(
            net.local_present_client.0,
            sim::ClientAction::Chat {
                team_only: state.team_only,
                text: sim::chat::payload(&state.line),
            },
        )
    {
        state.error = Some(error.to_string());
        return;
    }
    state.open = false;
    state.line.clear();
    state.caret = 0;
}

pub(crate) fn keyboard(
    frame: &FrameState,
    net: &mut net::NetState,
    hud: &hud::HudState,
    replay: &replay::ReplayState,
    console: &mut ConsoleDomain,
) {
    let Some(state) = console.chat.as_mut() else {
        return;
    };
    let events = &frame.input_events;
    let binds = console.key_binds.get();
    let menus = hud.menu_state();
    let input = &frame.input_frame;
    let pads = &frame.gamepads;
    let active = &frame.active_pad;

    state.captured = false;
    let available = frame.screen == frame::AppScreen::InGame && replay.playback.is_none();
    let modal = console.state.open || menus.is_some_and(|menus| menus.captures_input());
    if !available || modal {
        state.open = false;
        state.line.clear();
        return;
    }
    let wheel_direction = events.wheel.iter().find_map(|event| {
        if event.y > 0.0 {
            Some(BindButton::WheelUp)
        } else if event.y < 0.0 {
            Some(BindButton::WheelDown)
        } else {
            None
        }
    });
    if !state.open {
        let inputs = crate::BindInputs::new(&input.keys, &input.mouse)
            .with_pad(active.0.and_then(|id| pads.get(id)));
        for (button, id) in binds
            .iter()
            .filter(|(button, _)| !matches!(button, BindButton::Key(_)))
        {
            let team_only = match input_iw4::command_name(id) {
                Some("chatmodepublic") => false,
                Some("chatmodeteam") => true,
                _ => continue,
            };
            if inputs.just_pressed(button) || wheel_direction == Some(button) {
                state.begin(team_only);
                return;
            }
        }
    }
    for event in events.keyboard.iter().filter(|e| e.state == ButtonState::Pressed) {
        if !state.open {
            if !event.repeat {
                match event
                    .key_code
                    .and_then(|code| binds.get(BindButton::Key(code)))
                    .and_then(input_iw4::command_name)
                {
                    Some("chatmodepublic") => state.begin(false),
                    Some("chatmodeteam") => state.begin(true),
                    _ => {}
                }
            }
            continue;
        }
        state.captured = true;
        match event.key_code {
            Some(KeyCode::Escape | KeyCode::Backquote) => {
                state.open = false;
                state.line.clear();
            }
            Some(KeyCode::Enter | KeyCode::NumpadEnter) => submit(state, net),
            Some(KeyCode::ArrowLeft) => {
                state.caret = state.line[..state.caret]
                    .char_indices()
                    .last()
                    .map_or(0, |(i, _)| i);
            }
            Some(KeyCode::ArrowRight) => {
                state.caret += state.line[state.caret..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8);
            }
            Some(KeyCode::Home) => state.caret = 0,
            Some(KeyCode::End) => state.caret = state.line.len(),
            Some(KeyCode::Backspace) if state.caret > 0 => {
                let end = state.caret;
                let start = state.line[..end].char_indices().last().unwrap().0;
                state.line.replace_range(start..end, "");
                state.caret = start;
            }
            Some(KeyCode::Delete) if state.caret < state.line.len() => {
                let start = state.caret;
                let end = start + state.line[start..].chars().next().unwrap().len_utf8();
                state.line.replace_range(start..end, "");
            }
            _ => {
                if let Some(text) = &event.text {
                    for ch in text.chars().filter(|c| !c.is_control()) {
                        if state.line.len() + ch.len_utf8() < sim::chat::CHAT_BYTES {
                            let caret = state.caret;
                            state.line.insert(caret, ch);
                            state.caret += ch.len_utf8();
                        }
                    }
                }
            }
        }
    }
}

fn commands(
    cmds: &[ConsoleCommand],
    frame: &FrameState,
    net: &mut net::NetState,
    replay: &replay::ReplayState,
    console: &mut ConsoleDomain,
) {
    let matching: Vec<&ConsoleCommand> = cmds
        .iter()
        .filter(|c| {
            matches!(
                c.name.as_str(),
                "chatmodepublic" | "chatmodeteam" | "say" | "say_team"
            )
        })
        .collect();
    let capacity = console.settings.log_capacity;
    let Some(state) = console.chat.as_mut() else {
        for cmd in matching {
            console
                .state
                .echo(format!("{}: join a match first", cmd.name), capacity);
        }
        return;
    };
    for cmd in matching {
        if frame.screen != frame::AppScreen::InGame || replay.playback.is_some() {
            console
                .state
                .echo("chat: requires a live match", capacity);
            continue;
        }
        let team = matches!(cmd.name.as_str(), "chatmodeteam" | "say_team");
        state.begin(team);
        if matches!(cmd.name.as_str(), "say" | "say_team") {
            state.line = sim::chat::clean(&cmd.args.join(" "));
            submit(state, net);
        } else {
            console.state.open = false;
        }
    }
}

fn display(
    frame: &FrameState,
    net: &net::NetState,
    session: &session::SessionState,
    ui: &mut ui::UiState,
    console: &mut ConsoleDomain,
) {
    let Some(state) = console.chat.as_mut() else {
        net.svc_game_notifies
            .read(&mut console.chat_svc_cursor)
            .for_each(drop);
        ui.native_ui.set(ui::native_ui::UiCanvasSlot::Chat, None);
        return;
    };
    let now = frame.time_real.elapsed_secs_f64();
    let strings = session.session_presentation.as_ref();
    for msg in net
        .svc_game_notifies
        .read(&mut console.chat_svc_cursor)
        .filter(|m| m.tag == net::SVC_CHAT)
    {
        let (name, body) = msg
            .name
            .split_once(sim::HUD_PRINT_ARG_SEPARATOR)
            .unwrap_or(("", &msg.name));
        let (team, localized) = msg
            .key
            .split_once(':')
            .map_or((msg.key.as_str(), false), |(team, kind)| {
                (team, kind == "localized")
            });
        let body = if localized {
            let key = body.strip_prefix(": ").unwrap_or(body);
            format!(
                ": {}",
                strings
                    .map(|state| &state.strings)
                    .and_then(|s| s.0.text(key))
                    .unwrap_or(key)
            )
        } else {
            body.to_owned()
        };
        state
            .recent
            .push_back((now, name.to_owned(), body, team.parse().unwrap_or(0)));
        while state.recent.len() > 5 {
            state.recent.pop_front();
        }
    }
    while state.recent.front().is_some_and(|(at, ..)| now - at > 8.0) {
        state.recent.pop_front();
    }
    let in_game = frame.screen == frame::AppScreen::InGame;
    let local = net.local_present_client.0;
    let presented = &net.presented;
    let local_team = presented
        .snapshot()
        .and_then(|s| s.meta.for_client(local))
        .map_or(0, |m| m.client_state_team);
    let Some(window) = frame.window.as_ref().map(|runtime| &runtime.window) else {
        ui.native_ui.set(ui::native_ui::UiCanvasSlot::Chat, None);
        return;
    };
    if !in_game || (state.recent.is_empty() && !state.open) {
        ui.native_ui.set(ui::native_ui::UiCanvasSlot::Chat, None);
        return;
    }
    use ui::native_ui::canvas::{Canvas, text_width};
    let mut canvas = Canvas::new(window.width(), window.height());
    let x = 12.;
    let y = window.height() * 0.25;
    let size = 12.;
    let paint = |canvas: &mut Canvas, x, y, color, text: &str| {
        canvas.text([x + 1., y + 1.], size, [0., 0., 0., 1.], text);
        canvas.text([x, y], size, color, text);
    };
    let mut next_y = y;
    for (_, name, body, team) in &state.recent {
        let rgba = presented.snapshot().map_or([1.; 4], |s| {
            hud::team_name_color(local_team, *team, s.meta.script_dvars(local))
        });
        paint(&mut canvas, x, next_y, rgba, name);
        paint(
            &mut canvas,
            x + text_width(&ui.font.0, size, name),
            next_y,
            [1.; 4],
            body,
        );
        next_y += size + 3.;
    }
    let next = if in_game && state.open {
        let label = if state.team_only { "Team" } else { "Say" };
        format!(
            "{label}: {}|{}{}",
            &state.line[..state.caret],
            &state.line[state.caret..],
            state
                .error
                .as_ref()
                .map_or(String::new(), |e| format!("\n{e}"))
        )
    } else {
        String::new()
    };
    paint(&mut canvas, x, next_y, [1.; 4], &next);
    ui.native_ui
        .set(ui::native_ui::UiCanvasSlot::Chat, Some(std::sync::Arc::new(canvas)));
}
