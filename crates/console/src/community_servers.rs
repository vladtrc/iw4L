use crate::{ConsoleCommand, ConsoleDomain};
use frame::FrameState;

#[derive(Default)]
pub(crate) struct CommunityPickerState {
    choice: Option<String>,
    error: Option<String>,
    restarting: bool,
    population: Vec<Option<u32>>,
}

pub(crate) fn community_server_menu(
    commands: &[ConsoleCommand],
    frame: &mut FrameState,
    net: &net::NetState,
    ui: &ui::UiState,
    console: &mut ConsoleDomain,
) {
    let servers = &ui.community_servers;
    let counts = net.community_player_counts.as_ref();
    let dvars = &mut frame.ui_menu_dvars;
    let state = &mut console.community_picker_state;

    let mut refresh = dvars.choices("ui_community_server").is_none();
    if let Some(counts) = counts.and_then(|counts| counts.snapshot())
        && counts != state.population
    {
        state.population = counts;
        refresh = true;
    }
    let counts = &state.population;
    let online = servers
        .selected
        .parse::<usize>()
        .ok()
        .and_then(|index| counts.get(index))
        .copied()
        .flatten();
    dvars.set(
        "ui_players_online",
        online.map_or_else(
            || "Players online: unavailable".to_owned(),
            |count| format!("{count} players online"),
        ),
    );
    if refresh {
        dvars.set_choices("ui_community_server", servers.display_choices(counts));
    }
    let choice = state
        .choice
        .get_or_insert_with(|| servers.selected.clone());
    let in_menu = frame.screen == frame::AppScreen::MainMenu;
    let locked = !in_menu
        || frame.ui_party_state.in_lobby
        || servers.choices.iter().all(|(_, value)| value.is_empty());
    let mut echo = crate::feature_dispatch::ConsoleEcho::new(
        &mut console.state,
        &console.settings,
        &mut console.line,
    );
    for command in commands {
        if !matches!(command.name.as_str(), "set" | "seta") {
            continue;
        }
        let [name, value, ..] = command.args.as_slice() else {
            continue;
        };
        match name.as_str() {
            "ui_community_server" if !locked => {
                if servers.choices.iter().any(|(_, option)| option == value) {
                    *choice = value.clone();
                    state.error = None;
                }
            }
            "ui_community_apply" if value == "1" && !state.restarting => {
                if locked {
                    echo.write(
                        "Leave the lobby and return to the main menu before switching servers.",
                    );
                } else if !choice.is_empty() && *choice != servers.selected {
                    match servers.restart(choice) {
                        Ok(()) => {
                            state.restarting = true;
                            diag::lifecycle_boundary("quit_requested", " via=community_switch");
                            frame.exit.request(0);
                        }
                        Err(cause) => {
                            echo.write(format!("Community switch: {cause}"));
                            state.error = Some(cause);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    dvars.set("ui_community_menu", u8::from(in_menu).to_string());
    dvars.set("ui_community_server", choice.clone());
    dvars.set("ui_community_locked", u8::from(locked).to_string());
    dvars.set(
        "ui_community_apply_disabled",
        u8::from(locked || choice.is_empty() || *choice == servers.selected || state.restarting)
            .to_string(),
    );
    let current = servers
        .choices
        .iter()
        .find(|(_, value)| *value == servers.selected && !value.is_empty())
        .map(|(label, _)| label.as_str())
        .unwrap_or("None");
    dvars.set("ui_community_current", format!("Current server: {current}"));
    let hint = if let Some(error) = state.error.as_deref() {
        error
    } else if frame.ui_party_state.in_lobby {
        "Leave your lobby before switching servers."
    } else if servers.choices.iter().all(|(_, value)| value.is_empty()) {
        "Add .iw4l-server files beside the game, then restart."
    } else {
        "Applying a server restarts the game and checks its updates."
    };
    dvars.set("ui_community_hint", hint);
}
