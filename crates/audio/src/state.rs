use frame::controller::{GamepadRumbleRequest, Gamepads, RumbleQueue};
use frame::{EventJournal, JournalCursor};

use crate::ambient::{
    CreateFxOneshotEmitters, LoadingAudio, MapAmbientBooted, MapSources, PreparedMatchAudio,
    ResidentSoundBank, SessionMapScriptSound, SoundBankCompose, SoundBankNamespace, SoundIwd,
};
use crate::backend::AudioScope;
use crate::breath::{BreathAudio, BreathSources};
use crate::clip_store::{ClipStore, CueFeedback, ResidentClipCache};
use crate::destructible_loops::DestructibleSources;
use crate::entity_events::NotetrackSoundTable;
use crate::eq::ScriptEq;
use crate::flame_loops::FlameStreams;
use crate::frontend::{FrontendAudio, MenuSources};
use crate::match_set::{AudioReady, AudioSilent, MatchClipPrep};
use crate::match_voices::AnnouncerRoutes;
use crate::messages::{
    AliasCommand, BoundWeaponSound, FlameFire, Footstep, LandSound, ViewmodelNotetracks,
    WeaponSound,
};
use crate::playback::{MissingAliasGaps, SoundBank};
use crate::projectile_loops::ProjectileLoops;
use crate::room_mix::RoomAudioMix;
use crate::rumble::{PlayRumble, RumblePlayback, ScriptRumbleRequest};
use crate::runtime::{AudioRuntime, AudioWorker};
use crate::script_ambient::ScriptAmbientPlayback;
use crate::script_mix::{ChannelAudioMix, ScriptAudioMix};
use crate::script_music::ScriptMusicPlayback;
use crate::script_sounds::ScriptSounds;
use crate::shellshock::ShellshockSources;
use crate::start::StartDecisions;
use crate::time_scale::SoundTimeScale;

pub struct AudioState {
    // Core runtime & worker
    pub runtime: Option<AudioRuntime>,
    pub worker: Option<AudioWorker>,
    pub silent: bool,

    // Persistent / App-scoped
    pub(crate) resident_clip_cache: ResidentClipCache,
    pub missing_alias_gaps: MissingAliasGaps,
    pub start_decisions: StartDecisions,
    pub frontend_audio: Option<FrontendAudio>,
    pub(crate) menu_sources: MenuSources,
    pub(crate) frontend_cue_feedback: CueFeedback,

    // Loading-scoped
    pub loading_audio: LoadingAudio,
    pub(crate) resident_sound_bank: ResidentSoundBank,
    pub(crate) sound_bank_compose: Option<SoundBankCompose>,
    pub prepared_match_audio: Option<PreparedMatchAudio>,
    pub(crate) staged_match_audio: Option<PreparedMatchAudio>,

    // Match-scoped (MatchScope::Live)
    pub sound_iwd: Option<SoundIwd>,
    pub clip_store: Option<ClipStore>,
    pub sound_bank: Option<SoundBank>,
    pub(crate) sound_bank_namespace: Option<SoundBankNamespace>,
    pub session_map_script_sound: Option<SessionMapScriptSound>,
    pub createfx_oneshot_emitters: Option<CreateFxOneshotEmitters>,
    pub ready: AudioReady,
    pub(crate) match_clip_prep: MatchClipPrep,
    pub(crate) announcer_routes: AnnouncerRoutes,
    pub(crate) notetrack_sound_table: NotetrackSoundTable,
    pub(crate) script_music: ScriptMusicPlayback,
    pub(crate) script_sounds: ScriptSounds,
    pub(crate) room_audio_mix: RoomAudioMix,
    pub(crate) script_eq: ScriptEq,

    // Timeline-scoped (Timeline::Live / Killcam)
    pub(crate) cue_feedback: CueFeedback,
    pub map_ambient_booted: MapAmbientBooted,
    pub(crate) map_sources: MapSources,
    pub(crate) script_ambient: ScriptAmbientPlayback,
    pub(crate) destructible_sources: DestructibleSources,
    pub(crate) flame_streams: FlameStreams,
    pub(crate) projectile_loops: ProjectileLoops,
    pub(crate) shellshock_sources: ShellshockSources,
    pub(crate) breath_sources: BreathSources,
    pub(crate) breath_audio: BreathAudio,
    pub(crate) rumble_playback: RumblePlayback,
    pub(crate) script_audio_mix: ScriptAudioMix,
    pub(crate) channel_audio_mix: ChannelAudioMix,
    pub(crate) sound_time_scale: SoundTimeScale,

    // Timeline-scoped message journals
    pub alias_commands: EventJournal<AliasCommand>,
    pub footsteps: EventJournal<Footstep>,
    pub weapon_sounds: EventJournal<WeaponSound>,
    pub bound_weapon_sounds: EventJournal<BoundWeaponSound>,
    pub viewmodel_notetracks: EventJournal<ViewmodelNotetracks>,
    pub land_sounds: EventJournal<LandSound>,
    pub flame_fires: EventJournal<FlameFire>,
    pub(crate) play_rumbles: EventJournal<PlayRumble>,
    pub(crate) script_rumbles: EventJournal<ScriptRumbleRequest>,

    // Journal reader cursors
    pub(crate) svc_local_sound_cursor: JournalCursor,
    pub(crate) svc_script_audio_eq_cursor: JournalCursor,
    pub(crate) svc_script_audio_mix_cursor: JournalCursor,
    pub(crate) svc_script_audio_music_cursor: JournalCursor,
    pub(crate) svc_script_audio_sounds_cursor: JournalCursor,
    pub(crate) svc_script_audio_time_scale_cursor: JournalCursor,
    pub(crate) svc_script_audio_room_cursor: JournalCursor,
    pub(crate) life_ended_breath_cursor: JournalCursor,
    pub(crate) life_ended_shellshock_cursor: JournalCursor,
    pub(crate) test_rumble_cursor: JournalCursor,
    pub(crate) alias_cursor: JournalCursor,
    pub(crate) footstep_cursor: JournalCursor,
    pub(crate) weapon_sound_cursor: JournalCursor,
    pub(crate) bound_weapon_sound_cursor: JournalCursor,
    pub(crate) viewmodel_notetrack_cursor: JournalCursor,
    pub(crate) land_sound_cursor: JournalCursor,
    pub(crate) flame_fire_cursor: JournalCursor,
    pub(crate) play_rumble_cursor: JournalCursor,
    pub(crate) script_rumble_cursor: JournalCursor,
}

impl AudioState {
    pub fn new() -> Self {
        let silent = AudioSilent::active();
        if silent {
            diag::info!(Audio, "audio: Silent (IW4L_SOUND=off)");
        }
        let (runtime, worker) = AudioRuntime::start(!silent);
        Self {
            runtime: Some(runtime),
            worker: Some(worker),
            silent,
            resident_clip_cache: ResidentClipCache::default(),
            missing_alias_gaps: MissingAliasGaps::default(),
            start_decisions: StartDecisions::default(),
            frontend_audio: None,
            menu_sources: MenuSources::default(),
            frontend_cue_feedback: CueFeedback::default(),
            loading_audio: LoadingAudio::default(),
            resident_sound_bank: ResidentSoundBank::default(),
            sound_bank_compose: None,
            prepared_match_audio: None,
            staged_match_audio: None,
            sound_iwd: None,
            clip_store: None,
            sound_bank: None,
            sound_bank_namespace: None,
            session_map_script_sound: None,
            createfx_oneshot_emitters: None,
            ready: AudioReady::default(),
            match_clip_prep: MatchClipPrep::default(),
            announcer_routes: AnnouncerRoutes::default(),
            notetrack_sound_table: NotetrackSoundTable::default(),
            script_music: ScriptMusicPlayback::default(),
            script_sounds: ScriptSounds::default(),
            room_audio_mix: RoomAudioMix::default(),
            script_eq: ScriptEq::default(),
            cue_feedback: CueFeedback::default(),
            map_ambient_booted: MapAmbientBooted::default(),
            map_sources: MapSources::default(),
            script_ambient: ScriptAmbientPlayback::default(),
            destructible_sources: DestructibleSources::default(),
            flame_streams: FlameStreams::default(),
            projectile_loops: ProjectileLoops::default(),
            shellshock_sources: ShellshockSources::default(),
            breath_sources: BreathSources::default(),
            breath_audio: BreathAudio::default(),
            rumble_playback: RumblePlayback::default(),
            script_audio_mix: ScriptAudioMix::default(),
            channel_audio_mix: ChannelAudioMix::default(),
            sound_time_scale: SoundTimeScale::default(),
            alias_commands: EventJournal::default(),
            footsteps: EventJournal::default(),
            weapon_sounds: EventJournal::default(),
            bound_weapon_sounds: EventJournal::default(),
            viewmodel_notetracks: EventJournal::default(),
            land_sounds: EventJournal::default(),
            flame_fires: EventJournal::default(),
            play_rumbles: EventJournal::default(),
            script_rumbles: EventJournal::default(),
            svc_local_sound_cursor: JournalCursor::default(),
            svc_script_audio_eq_cursor: JournalCursor::default(),
            svc_script_audio_mix_cursor: JournalCursor::default(),
            svc_script_audio_music_cursor: JournalCursor::default(),
            svc_script_audio_sounds_cursor: JournalCursor::default(),
            svc_script_audio_time_scale_cursor: JournalCursor::default(),
            svc_script_audio_room_cursor: JournalCursor::default(),
            life_ended_breath_cursor: JournalCursor::default(),
            life_ended_shellshock_cursor: JournalCursor::default(),
            test_rumble_cursor: JournalCursor::default(),
            alias_cursor: JournalCursor::default(),
            footstep_cursor: JournalCursor::default(),
            weapon_sound_cursor: JournalCursor::default(),
            bound_weapon_sound_cursor: JournalCursor::default(),
            viewmodel_notetrack_cursor: JournalCursor::default(),
            land_sound_cursor: JournalCursor::default(),
            flame_fire_cursor: JournalCursor::default(),
            play_rumble_cursor: JournalCursor::default(),
            script_rumble_cursor: JournalCursor::default(),
        }
    }

    pub fn advance_journals(&mut self) {
        self.alias_commands.advance();
        self.footsteps.advance();
        self.weapon_sounds.advance();
        self.bound_weapon_sounds.advance();
        self.viewmodel_notetracks.advance();
        self.land_sounds.advance();
        self.flame_fires.advance();
        self.play_rumbles.advance();
        self.script_rumbles.advance();
    }

    pub fn prepared_match_audio_key(&self) -> Option<frame::MatchKey> {
        self.prepared_match_audio
            .as_ref()
            .map(|prepared| prepared.match_key)
    }

    pub fn stage_prepared_match_audio(&mut self) {
        if let Some(prepared) = self.prepared_match_audio.take() {
            self.staged_match_audio = Some(prepared);
        }
    }

    pub fn exit_loading_scope(&mut self) {
        self.loading_audio = LoadingAudio::default();
        self.resident_sound_bank = ResidentSoundBank::default();
        self.sound_bank_compose = None;
        self.prepared_match_audio = None;
    }

    pub fn discard_staging(&mut self, retiring: &mut frame::Retiring) {
        if let Some(staged) = self.staged_match_audio.take() {
            retiring.hand_over(staged);
        }
    }

    pub fn exit_timeline_scope(&mut self, gamepads: &Gamepads, rumble_queue: &mut RumbleQueue) {
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.stop_scope(AudioScope::Match);
        }
        for gamepad in gamepads.ids() {
            rumble_queue.push(GamepadRumbleRequest::Stop { gamepad });
        }
        self.cue_feedback = CueFeedback::default();
        self.map_ambient_booted = MapAmbientBooted::default();
        self.map_sources = MapSources::default();
        self.script_ambient = ScriptAmbientPlayback::default();
        self.destructible_sources = DestructibleSources::default();
        self.flame_streams = FlameStreams::default();
        self.projectile_loops = ProjectileLoops::default();
        self.shellshock_sources = ShellshockSources::default();
        self.breath_sources = BreathSources::default();
        self.breath_audio = BreathAudio::default();
        self.rumble_playback = RumblePlayback::default();
        self.script_audio_mix = ScriptAudioMix::default();
        self.channel_audio_mix = ChannelAudioMix::default();
        self.sound_time_scale = SoundTimeScale::default();
        self.alias_commands.clear();
        self.footsteps.clear();
        self.weapon_sounds.clear();
        self.bound_weapon_sounds.clear();
        self.viewmodel_notetracks.clear();
        self.land_sounds.clear();
        self.flame_fires.clear();
        self.play_rumbles.clear();
        self.script_rumbles.clear();
    }

    pub fn exit_match_scope(&mut self, retiring: &mut frame::Retiring) {
        if let Some(runtime) = self.runtime.as_ref() {
            runtime.reset_match_effects();
            runtime.stop_scope(AudioScope::MatchMusic);
            runtime.set_media_service(None);
            runtime.set_event_context(None);
            runtime.set_cue_mix(None);
        }
        if let Some(v) = self.sound_iwd.take() {
            retiring.hand_over(v);
        }
        if let Some(v) = self.clip_store.take() {
            retiring.hand_over(v);
        }
        if let Some(v) = self.sound_bank.take() {
            retiring.hand_over(v);
        }
        if let Some(v) = self.sound_bank_namespace.take() {
            retiring.hand_over(v);
        }
        self.session_map_script_sound = None;
        self.createfx_oneshot_emitters = None;
        self.ready = AudioReady::default();
        self.match_clip_prep = MatchClipPrep::default();
        self.announcer_routes = AnnouncerRoutes::default();
        self.notetrack_sound_table = NotetrackSoundTable::default();
        self.script_music = ScriptMusicPlayback::default();
        self.script_sounds = ScriptSounds::default();
        self.room_audio_mix = RoomAudioMix::default();
        self.script_eq = ScriptEq::default();
    }

    pub fn enter_match_scope(&mut self) {
        if let Some(staged) = self.staged_match_audio.take() {
            let (iwd, clips, bank, namespace) = staged.into_parts();
            self.sound_iwd = Some(iwd);
            self.clip_store = Some(clips);
            self.sound_bank = Some(bank);
            self.sound_bank_namespace = Some(namespace);
        }
    }
}

impl Default for AudioState {
    fn default() -> Self {
        Self::new()
    }
}
