use crate::{BindButton, ConsoleCommand, ConsoleSettings, ConsoleState, KeyBinds};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use frame::clock::prelude::*;
use frame::ScopeApp;
use frame::input::{ButtonState, InputFrame, KeyCode, KeyboardInput, MouseWheel};
use frame::window::WindowRuntime;

#[derive(Resource, Default)]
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

pub(crate) fn install(app: &mut App) {
    app.scoped::<ChatState>(frame::MatchScope::Live)
        .add_systems(
            Update,
            (commands, display).chain().in_set(net::ClientSet::Diag),
        );
}

#[derive(SystemParam)]
pub(crate) struct ChatOutbox<'w> {
    local: Res<'w, net::LocalPresentClient>,
    inbox: ResMut<'w, net::ClientActionInbox>,
}

fn submit(state: &mut ChatState, outbox: &mut ChatOutbox) {
    if !state.line.trim().is_empty()
        && let Err(error) = outbox.inbox.push(
            outbox.local.0,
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

#[expect(
    clippy::type_complexity,
    reason = "Bevy system parameters keep scheduler resource access explicit."
)]
pub(crate) fn keyboard(
    mut events: MessageReader<KeyboardInput>,
    state: Option<ResMut<ChatState>>,
    binds: Res<KeyBinds>,
    (console, menus, screen, playback): (
        Res<ConsoleState>,
        hud::MenuState<'_>,
        Res<frame::AppScreen>,
        Option<Res<replay::ReplayPlayback>>,
    ),
    (input, pads, active, mut wheel): (
        Res<InputFrame>,
        Res<frame::controller::Gamepads>,
        Res<frame::ActivePad>,
        MessageReader<MouseWheel>,
    ),
    mut outbox: ChatOutbox,
) {
    let Some(mut state) = state else {
        events.clear();
        return;
    };
    state.captured = false;
    let available = *screen == frame::AppScreen::InGame && playback.is_none();
    let modal = console.open || menus.is_some_and(|menus| menus.captures_input());
    if !available || modal {
        state.open = false;
        state.line.clear();
        events.clear();
        return;
    }
    let wheel_direction = wheel.read().find_map(|event| {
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
                events.clear();
                return;
            }
        }
    }
    for event in events.read().filter(|e| e.state == ButtonState::Pressed) {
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
            Some(KeyCode::Enter | KeyCode::NumpadEnter) => submit(&mut state, &mut outbox),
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
    mut events: MessageReader<ConsoleCommand>,
    state: Option<ResMut<ChatState>>,
    (screen, playback): (Res<frame::AppScreen>, Option<Res<replay::ReplayPlayback>>),
    mut outbox: ChatOutbox,
    mut console: ResMut<ConsoleState>,
    settings: Res<ConsoleSettings>,
) {
    let Some(mut state) = state else {
        for cmd in events.read().filter(|c| {
            matches!(
                c.name.as_str(),
                "chatmodepublic" | "chatmodeteam" | "say" | "say_team"
            )
        }) {
            console.echo(
                format!("{}: join a match first", cmd.name),
                settings.log_capacity,
            );
        }
        return;
    };
    for cmd in events.read().filter(|c| {
        matches!(
            c.name.as_str(),
            "chatmodepublic" | "chatmodeteam" | "say" | "say_team"
        )
    }) {
        if *screen != frame::AppScreen::InGame || playback.is_some() {
            console.echo("chat: requires a live match", settings.log_capacity);
            continue;
        }
        let team = matches!(cmd.name.as_str(), "chatmodeteam" | "say_team");
        state.begin(team);
        if matches!(cmd.name.as_str(), "say" | "say_team") {
            state.line = sim::chat::clean(&cmd.args.join(" "));
            submit(&mut state, &mut outbox);
        } else {
            console.open = false;
        }
    }
}

fn display(
    mut messages: MessageReader<net::SvcGameNotify>,
    state: Option<ResMut<ChatState>>,
    time: Res<Time<Real>>,
    (screen, local, presented, strings): (
        Res<frame::AppScreen>,
        Res<net::LocalPresentClient>,
        Res<net::PresentedSnapshot>,
        Option<Res<assets::SessionPresentation>>,
    ),
    mut ui: ResMut<ui::native_ui::NativeUi>,
    font: Res<ui::native_ui::NativeUiFont>,
    windows: Option<Res<WindowRuntime>>,
) {
    let Some(mut state) = state else {
        messages.clear();
        ui.set(ui::native_ui::UiCanvasSlot::Chat, None);
        return;
    };
    let now = time.elapsed_secs_f64();
    for msg in messages.read().filter(|m| m.tag == net::SVC_CHAT) {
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
                    .as_deref()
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
    let in_game = *screen == frame::AppScreen::InGame;
    let local_team = presented
        .snapshot()
        .and_then(|s| s.meta.for_client(local.0))
        .map_or(0, |m| m.client_state_team);
    let Some(window) = windows.as_deref().map(|runtime| &runtime.window) else {
        ui.set(ui::native_ui::UiCanvasSlot::Chat, None);
        return;
    };
    if !in_game || (state.recent.is_empty() && !state.open) {
        ui.set(ui::native_ui::UiCanvasSlot::Chat, None);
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
            hud::team_name_color(local_team, *team, s.meta.script_dvars(local.0))
        });
        paint(&mut canvas, x, next_y, rgba, name);
        paint(
            &mut canvas,
            x + text_width(&font.0, size, name),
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
    ui.set(ui::native_ui::UiCanvasSlot::Chat, Some(std::sync::Arc::new(canvas)));
}
