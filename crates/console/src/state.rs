//! Plain-Rust console domain state owned by the composition root.
use std::collections::{BTreeMap, HashSet, VecDeque};

use asset_core::FamilyId;
use frame::{FrameState, JournalCursor, Tracked, TransitionCursor, UiMenuKey};

use crate::feature_dispatch::{ConsoleEcho, DebugPosOverlay};
use crate::plugin::{NativeClipboard, PhysicalInputState};
use crate::{
    ConsoleCommand, ConsoleCommandJournal, ConsoleCommandQueue, ConsoleDispatch, ConsoleInputState,
    ConsoleLine, ConsoleQueue, ConsoleRegistry, ConsoleSettings, ConsoleState, KeyBinds,
};

/// Everything the console owns: the prompt, its scrollback, the command FIFO,
/// key binds, and the per-feature state of every console-routed menu.
pub struct ConsoleDomain {
    pub settings: ConsoleSettings,
    pub state: ConsoleState,
    pub line: ConsoleLine,
    pub(crate) clipboard: NativeClipboard,
    pub input_state: ConsoleInputState,
    pub key_binds: Tracked<KeyBinds>,
    pub command_queue: ConsoleCommandQueue,
    pub dispatch: ConsoleDispatch,
    pub registry: ConsoleRegistry,
    pub queue: ConsoleQueue,
    /// Every command dispatched this frame. Advanced once per frame by the
    /// composition root; other domains may read it with their own cursor.
    pub command_journal: ConsoleCommandJournal,
    pub(crate) dispatch_cursor: JournalCursor,
    pub(crate) frame_commands: Vec<ConsoleCommand>,
    pub debug_pos_overlay: DebugPosOverlay,
    pub(crate) film_render: Option<crate::feature_dispatch::film::FilmRender>,

    pub(crate) stdin: Option<crate::startup::StdinCommands>,
    pub(crate) chat: Option<crate::chat::ChatState>,
    pub(crate) cinematic: Option<crate::cinematic::Cinematic>,
    pub(crate) script_playback: crate::cinematic::ScriptPlayback,
    pub(crate) weapon_completion_slot: crate::weapon_dispatch::CompletionSlot,
    pub(crate) weapon_completion_state: crate::weapon_dispatch::WeaponCompletionState,
    pub(crate) sent_player_name: crate::user_settings::SentPlayerName,
    pub(crate) sent_player_profile: crate::barracks_menu::SentPlayerProfile,
    pub(crate) pending_menu_binding: crate::user_settings::PendingMenuBinding,
    pub(crate) folder_picks: crate::game_folders::FolderPicks,
    pub(crate) saved_position: crate::saved_position::SavedPosition,
    pub(crate) account_persistence: crate::local_account::AccountPersistence,

    // Per-feature state (formerly system-local)
    pub(crate) barracks_menu_state: crate::barracks_menu::BarracksMenuState,
    pub(crate) campaign_levels: Vec<String>,
    pub(crate) class_menu_state: crate::class_menu::ClassMenuState,
    pub(crate) community_picker_state: crate::community_servers::CommunityPickerState,
    pub(crate) frontend_state: crate::frontend::FrontendState,
    pub(crate) frontend_scope_cursor: TransitionCursor,
    pub(crate) game_folders_at_launch: Option<BTreeMap<FamilyId, String>>,
    pub(crate) game_folders_shown: Option<BTreeMap<FamilyId, String>>,
    pub(crate) gamepad_activity: crate::gamepad::PadActivity,
    pub(crate) gamepad_repeat: Option<(UiMenuKey, f32)>,
    pub(crate) menu_cmd_pending: VecDeque<ConsoleCommand>,
    pub(crate) menu_cmd_delay: f32,
    pub(crate) menu_cmd_reported: HashSet<String>,
    pub(crate) wheel_carry: f32,
    pub(crate) physical_input: PhysicalInputState,
    pub(crate) mark_sequence: u64,
    pub(crate) pad_layout_seen: Option<u8>,

    // Journal cursors
    pub(crate) chat_svc_cursor: JournalCursor,
    pub(crate) campaign_level_cursor: JournalCursor,
    pub(crate) cinematic_approved_cursor: JournalCursor,
    pub(crate) saved_position_life_cursor: JournalCursor,

    // Change-detection revisions
    pub(crate) last_net_diag_rev: u64,
    pub(crate) last_replay_diag_line: Option<String>,
    pub(crate) last_local_input_binds_rev: Option<u64>,
    pub(crate) last_client_action_binds_rev: Option<u64>,
    pub(crate) last_binding_view_binds_rev: Option<u64>,
    pub(crate) last_volume_settings_rev: Option<u64>,
    pub(crate) last_menu_settings_rev: Option<u64>,
    pub(crate) last_weapon_completion_revs: Option<(u64, u64, u64)>,
}

impl Default for ConsoleDomain {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsoleDomain {
    pub fn new() -> Self {
        Self {
            settings: ConsoleSettings::default(),
            state: ConsoleState::default(),
            line: ConsoleLine::default(),
            clipboard: NativeClipboard::default(),
            input_state: ConsoleInputState::default(),
            key_binds: Tracked::default(),
            command_queue: ConsoleCommandQueue::default(),
            dispatch: ConsoleDispatch::default(),
            registry: ConsoleRegistry::default(),
            queue: ConsoleQueue::default(),
            command_journal: ConsoleCommandJournal::default(),
            dispatch_cursor: JournalCursor::default(),
            frame_commands: Vec::new(),
            debug_pos_overlay: DebugPosOverlay::default(),
            film_render: None,
            stdin: crate::startup::spawn_stdin(),
            chat: None,
            cinematic: None,
            script_playback: Default::default(),
            weapon_completion_slot: Default::default(),
            weapon_completion_state: Default::default(),
            sent_player_name: Default::default(),
            sent_player_profile: Default::default(),
            pending_menu_binding: Default::default(),
            folder_picks: Default::default(),
            saved_position: Default::default(),
            account_persistence: Default::default(),
            barracks_menu_state: Default::default(),
            campaign_levels: Vec::new(),
            class_menu_state: Default::default(),
            community_picker_state: Default::default(),
            frontend_state: Default::default(),
            frontend_scope_cursor: TransitionCursor::default(),
            game_folders_at_launch: None,
            game_folders_shown: None,
            gamepad_activity: Default::default(),
            gamepad_repeat: None,
            menu_cmd_pending: VecDeque::new(),
            menu_cmd_delay: 0.0,
            menu_cmd_reported: HashSet::new(),
            wheel_carry: 0.0,
            physical_input: PhysicalInputState::default(),
            mark_sequence: 0,
            pad_layout_seen: None,
            chat_svc_cursor: JournalCursor::default(),
            campaign_level_cursor: JournalCursor::default(),
            cinematic_approved_cursor: JournalCursor::default(),
            saved_position_life_cursor: JournalCursor::default(),
            last_net_diag_rev: 0,
            last_replay_diag_line: None,
            last_local_input_binds_rev: None,
            last_client_action_binds_rev: None,
            last_binding_view_binds_rev: None,
            last_volume_settings_rev: None,
            last_menu_settings_rev: None,
            last_weapon_completion_revs: None,
        }
    }

    /// Log a console line: tracing, the one-line status, and scrollback.
    pub fn echo_line(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        diag::info!(Console, "{msg}");
        self.line.0 = msg.clone();
        self.state.echo(msg, self.settings.log_capacity);
    }

    pub(crate) fn echo(&mut self) -> ConsoleEcho<'_> {
        ConsoleEcho::new(&mut self.state, &self.settings, &mut self.line)
    }

    /// Commands dispatched during the current frame.
    pub fn frame_commands(&self) -> &[ConsoleCommand] {
        &self.frame_commands
    }

    pub fn advance_journals(&mut self) {
        self.command_journal.advance();
    }

    pub fn enter_match_scope(&mut self) {
        self.chat = Some(Default::default());
    }

    pub fn exit_match_scope(&mut self, frame: &mut FrameState, ui: &mut ui::UiState) {
        crate::cinematic::clear_script_cinematic(
            &mut self.cinematic,
            &mut self.script_playback,
            &mut frame.load_cinematic_playing,
        );
        crate::weapon_dispatch::clear_weapon_arg_completions(&self.weapon_completion_slot);
        crate::debug_move::clear_showpos_overlay(ui);
        self.chat = None;
        self.weapon_completion_state = Default::default();
        self.last_weapon_completion_revs = None;
        self.sent_player_name = Default::default();
        self.sent_player_profile = Default::default();
    }
}
