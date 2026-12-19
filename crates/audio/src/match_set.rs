use std::collections::{BTreeSet, HashSet};

use asset_audio::SoundCatalog;
use asset_core::FamilyId;
use asset_game::WeaponRegistry;
use assets::{LoadRuntime, MatchType10SoundHints, PreparedWeapons};
use frame::FrameState;

use crate::AudioState;
use crate::aliases::movement_prepare_names;
use crate::clip_store::{ClipKey, ClipStore, clip_keys_for_alias};

#[derive(Default)]
pub struct AudioReady(pub frame::WorldReadiness);

pub struct AudioSilent;

impl AudioSilent {
    pub fn active() -> bool {
        static SILENT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *SILENT.get_or_init(|| {
            std::env::var("IW4L_SOUND").is_ok_and(|value| matches!(value.as_str(), "off" | "0"))
        })
    }
}

const BACKGROUND_PREFETCH_PER_PASS: usize = 8;

const MATCH_HUD_PULSE: &[&str] = &["ui_pulse_text_type", "ui_pulse_text_delete"];

const MENU_CODE: [&str; 2] = ["mouse_over", "mouse_click"];

const MATCH_CLOCK: &[&str] = &["ui_mp_timer_countdown"];

#[derive(Default)]
struct MatchRequests {
    required: HashSet<ClipKey>,
    missing: BTreeSet<String>,
    resolved_aliases: usize,
    capacity_failure: bool,
}

#[derive(Default)]
pub(crate) struct MatchClipPrep {
    submitted: bool,
    capacity_failure: bool,
    required: HashSet<ClipKey>,
    background: Vec<ClipKey>,
    total: usize,
    stage: Option<asset_transport::StageHandle>,
    /// Resident sample bytes this process had already produced when the set
    /// was queued. The decoders count for the life of the process, so what
    /// this match cost is the distance from here.
    sample_bytes_at_queue: u64,
}

fn prepared_sample_bytes() -> u64 {
    crate::clip_prep_cost()
        .paths
        .iter()
        .map(|(_, cost)| cost.sample_bytes)
        .sum()
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_match_clips(
    frame: &FrameState,
    audio: &mut AudioState,
    weapons: Option<&PreparedWeapons>,
    type10: Option<&MatchType10SoundHints>,
    catalog: Option<&assets::FrontendContent>,
    teams: Option<&assets::SessionPresentation>,
    load: Option<&LoadRuntime>,
) {
    queue_match_clips(frame, audio, weapons, type10, catalog, teams, load);
    poll_match_audio_ready(audio);
}

#[allow(clippy::too_many_arguments)]
fn queue_match_clips(
    frame: &FrameState,
    audio: &mut AudioState,
    weapons: Option<&PreparedWeapons>,
    type10: Option<&MatchType10SoundHints>,
    catalog: Option<&assets::FrontendContent>,
    teams: Option<&assets::SessionPresentation>,
    loading: Option<&LoadRuntime>,
) {
    if audio.ready.0.state != frame::ReadinessState::Pending || audio.match_clip_prep.submitted {
        return;
    }
    if audio.silent {
        audio.ready.0.state = frame::ReadinessState::Silent;
        if let Some(loading) = loading.and_then(|state| state.process.as_ref()) {
            loading
                .progress
                .record_skipped(asset_transport::StageId::Audio);
        }
        diag::info!(Audio, "audio: AudioReady — Silent, no clips prepared");
        return;
    }
    if audio.pending_sound_bank.is_some() {
        return;
    }
    let Some(clips) = audio.clip_store.as_mut() else {
        audio.ready.0.state = frame::ReadinessState::Failed;
        if let Some(loading) = loading.and_then(|state| state.process.as_ref()) {
            loading
                .progress
                .begin(asset_transport::StageId::Audio, None)
                .fail();
        }
        diag::warn!(
            Audio,
            "audio: preparation failed — sound bank did not install"
        );
        return;
    };
    let (Some(weapons), Some(type10), Some(bank), Some(namespace), Some(script_sound)) = (
        weapons,
        type10,
        audio.sound_bank.as_ref(),
        audio.sound_bank_namespace.as_ref(),
        audio.session_map_script_sound.as_ref(),
    ) else {
        return;
    };
    if let Some(frontend) = audio.frontend_audio.as_ref() {
        frontend.clips.release_idle_streamed();
    }
    let identity = frame.launch_identity.as_deref();
    let mut set = MatchRequests::default();
    let mut bg_set = MatchRequests::default();
    let mut aliases = 0usize;
    let prefetch_all_weapons = std::env::var_os("IW4L_PREFETCH_ALL_WEAPON_AUDIO")
        .is_some_and(|v| v != "0" && v != "false");
    if prefetch_all_weapons {
        for weapon in 1..=weapons.registry().len() as u32 {
            aliases +=
                request_weapon_aliases(clips, &bank.0, weapons.registry(), weapon, &mut bg_set);
        }
    }
    for alias in movement_prepare_names() {
        aliases += 1;
        request_named(clips, &bank.0, FamilyId::IW4, alias, &mut set);
    }
    if let Some(identity) = identity {
        let ns = namespace.namespace;
        let zone = namespace.zone.as_str();
        if zone != identity.zone {
            return;
        }
        for emitter in bank.0.createfx_loop_sounds(ns, zone) {
            aliases += 1;
            request_named(clips, &bank.0, ns, &emitter.soundalias, &mut set);
        }
    }
    if let Some(identity) = identity {
        let (allies, axis) = crate::match_voices::voice_prefixes_for_zone(
            catalog.map(|content| &content.menus),
            Some(bank),
            identity,
        );
        let voices =
            crate::match_voices::team_voice_aliases(&bank.0, allies.as_deref(), axis.as_deref());
        let native = teams.map(|state| &state.teams.0);
        audio.announcer_routes = crate::match_voices::AnnouncerRoutes::build(
            &bank.0,
            namespace.namespace,
            [allies.as_deref(), axis.as_deref()],
            native,
            &voices,
        );
        diag::info!(
            Audio,
            "audio: announcer: {} of {} team voice aliases play as {:?}",
            audio.announcer_routes.len(),
            voices.len(),
            namespace.namespace
        );
        for alias in &voices {
            aliases += 1;
            let (ns, alias) = audio.announcer_routes.route(alias);
            request_named(clips, &bank.0, ns, alias, &mut bg_set);
        }
    }
    if let Some(alias) = script_sound.0.ambient_alias.as_deref() {
        aliases += 1;
        request_named(clips, &bank.0, namespace.namespace, alias, &mut set);
    }
    if let Some(catalog) = catalog.map(|content| &content.menus) {
        for alias in catalog.played_sound_aliases().into_iter().chain(MENU_CODE) {
            aliases += 1;
            request_named(clips, &bank.0, FamilyId::IW4, alias, &mut bg_set);
        }
    }
    for alias in MATCH_HUD_PULSE
        .iter()
        .chain([&"motiontracker_ping", &"motiontracker_pong"])
        .chain(crate::weapon_lock::ALIASES.iter())
        .chain([&gamemode_iw4::damage_feedback::HIT_ALERT_ALIAS])
        .chain(MATCH_CLOCK)
    {
        aliases += 1;
        let (ns, alias) = crate::aliases::match_ui_alias(namespace.namespace, alias);
        request_named(clips, &bank.0, ns, alias, &mut set);
    }
    let mut breath_policies = HashSet::new();
    for weapon in 1..=weapons.registry().len() as u32 {
        if weapons
            .registry()
            .bind_published_row(weapon)
            .ok()
            .and_then(|weapon| weapon.hud_facts())
            .is_some_and(|facts| facts.can_hold_breath)
            && let Some(policy) = weapons.registry().semantic_policy_of(weapon)
            && breath_policies.insert((policy.cue_namespace, policy.breath_cues))
        {
            let ns = policy.cue_namespace;
            for alias in policy.breath_cues.aliases() {
                aliases += 1;
                request_named(clips, &bank.0, ns, alias, &mut bg_set);
            }
        }
    }
    for alias in &type10.0 {
        aliases += 1;
        request_fx_type10(clips, &bank.0, alias, &mut bg_set);
    }
    set.missing.extend(bg_set.missing);
    if !set.missing.is_empty() {
        let names: Vec<&str> = set.missing.iter().map(String::as_str).collect();
        diag::info!(
            Audio,
            "audio: prefetch catalog gaps: {} aliases name no loaded sound: {}",
            names.len(),
            names.join(" ")
        );
    }

    audio.match_clip_prep.total = set.required.len();
    audio.match_clip_prep.required = set.required;
    audio.match_clip_prep.background = bg_set
        .required
        .into_iter()
        .filter(|k| !audio.match_clip_prep.required.contains(k))
        .collect();
    audio.match_clip_prep.capacity_failure = set.capacity_failure || bg_set.capacity_failure;
    audio.match_clip_prep.submitted = true;
    if let Some(loading) = loading.and_then(|state| state.process.as_ref()) {
        audio.match_clip_prep.sample_bytes_at_queue = prepared_sample_bytes();
        if audio.match_clip_prep.total == 0 && (set.resolved_aliases + bg_set.resolved_aliases) > 0
        {
            loading
                .progress
                .record_reused_scoped(asset_transport::StageId::Audio, "clips");
        } else {
            audio.match_clip_prep.stage = Some(loading.progress.begin(
                asset_transport::StageId::Audio,
                Some(audio.match_clip_prep.total as u64),
            ));
        }
    }
    diag::info!(
        Audio,
        "audio: match-set queued {} aliases ({} type-10), {} critical + {} background clips ({} workers); resident reused={} clips/{}B",
        aliases,
        type10.0.len(),
        audio.match_clip_prep.total,
        audio.match_clip_prep.background.len(),
        clips.workers(),
        clips.reused_resident().0,
        clips.reused_resident().1,
    );
    if audio.match_clip_prep.capacity_failure {
        fail_capacity(&mut audio.ready, &mut audio.match_clip_prep, Some(clips));
    } else if audio.match_clip_prep.total == 0 {
        mark_ready(&mut audio.ready, &mut audio.match_clip_prep, Some(clips));
    }
}

fn poll_match_audio_ready(audio: &mut AudioState) {
    if !audio.match_clip_prep.submitted || audio.match_clip_prep.capacity_failure {
        return;
    }
    let Some(clips) = audio.clip_store.as_mut() else {
        return;
    };
    if audio.ready.0.state != frame::ReadinessState::Pending {
        // Trickle background (announcer/menu/FX) clips asynchronously after match admission.
        let mut budget = BACKGROUND_PREFETCH_PER_PASS;
        while budget > 0 {
            let Some(key) = audio.match_clip_prep.background.pop() else {
                break;
            };
            match clips.prefetch(key) {
                crate::clip_store::MediaRequest::Submitted
                | crate::clip_store::MediaRequest::Resident => budget -= 1,
                crate::clip_store::MediaRequest::Deferred
                | crate::clip_store::MediaRequest::Refused => break,
                crate::clip_store::MediaRequest::Existing => {}
            }
        }
        return;
    }
    let mut capacity_failure = false;
    let mut deferred = false;
    audio.match_clip_prep.required.retain(|key| {
        if !deferred {
            match clips.prefetch(key.clone()) {
                crate::clip_store::MediaRequest::Submitted
                | crate::clip_store::MediaRequest::Resident
                | crate::clip_store::MediaRequest::Existing => {}
                crate::clip_store::MediaRequest::Deferred => deferred = true,
                crate::clip_store::MediaRequest::Refused => {
                    capacity_failure = true;
                    deferred = true;
                }
            }
        }
        match clips.ready(key) {
            Some(Err(
                crate::clip_store::ClipError::RequestLimit
                | crate::clip_store::ClipError::InvalidPcm(crate::media::PcmError::MemoryLimit),
            )) => {
                capacity_failure = true;
                false
            }
            Some(_) => false,
            None => true,
        }
    });
    if capacity_failure {
        audio.match_clip_prep.capacity_failure = true;
        fail_capacity(&mut audio.ready, &mut audio.match_clip_prep, Some(clips));
        return;
    }
    let done = audio
        .match_clip_prep
        .total
        .saturating_sub(audio.match_clip_prep.required.len());
    let decoded =
        prepared_sample_bytes().saturating_sub(audio.match_clip_prep.sample_bytes_at_queue);
    if let Some(stage) = audio.match_clip_prep.stage.as_ref() {
        stage.set_completed(done as u64);
        stage.set_bytes(decoded);
    }
    if audio.match_clip_prep.required.is_empty() {
        mark_ready(&mut audio.ready, &mut audio.match_clip_prep, Some(clips));
    }
}

fn fail_capacity(ready: &mut AudioReady, prep: &mut MatchClipPrep, clips: Option<&mut ClipStore>) {
    if let Some(stage) = prep.stage.take() {
        stage.fail();
    }
    diag::warn!(
        Audio,
        "audio: match media capacity exceeded; {} of {} clips pending; pcm={:?} decode={:?}",
        prep.required.len(),
        prep.total,
        crate::pcm_memory(),
        crate::decode_memory()
    );
    ready.0.state = frame::ReadinessState::Failed;
    if let Some(clips) = clips {
        clips.arm_match_live();
    }
}

fn mark_ready(ready: &mut AudioReady, prep: &mut MatchClipPrep, clips: Option<&mut ClipStore>) {
    if let Some(stage) = prep.stage.take() {
        stage.set_completed(prep.total as u64);
        stage.set_bytes(prepared_sample_bytes().saturating_sub(prep.sample_bytes_at_queue));
        stage.done();
    }
    if ready.0.state == frame::ReadinessState::Pending {
        ready.0.state = frame::ReadinessState::Ready;
        diag::info!(Audio, "audio: AudioReady ({} clips prepared)", prep.total);
        if let Some(clips) = clips {
            clips.arm_match_live();
        }
    }
}

fn request_named(
    clips: &mut ClipStore,
    bank: &SoundCatalog,
    ns: FamilyId,
    alias: &str,
    set: &mut MatchRequests,
) {
    let keys = clip_keys_for_alias(bank, ns, alias);
    if keys.is_empty() {
        set.missing.insert(alias.to_owned());
    } else {
        set.resolved_aliases += 1;
    }
    for key in keys.into_iter().filter(|key| key.is_loaded()) {
        match clips.ready(&key) {
            Some(Err(
                crate::clip_store::ClipError::RequestLimit
                | crate::clip_store::ClipError::InvalidPcm(crate::media::PcmError::MemoryLimit),
            )) => set.capacity_failure = true,
            Some(_) => {}
            None => {
                if set.required.len() == crate::clip_store::MEDIA_REQUEST_LIMIT
                    && !set.required.contains(&key)
                {
                    set.capacity_failure = true;
                } else {
                    set.required.insert(key);
                }
            }
        }
    }
}

fn request_fx_type10(
    clips: &mut ClipStore,
    bank: &SoundCatalog,
    alias: &str,
    set: &mut MatchRequests,
) {
    let Some(ns) = bank
        .index_unique(alias)
        .and_then(|index| bank.namespace_of_alias(index))
    else {
        return;
    };
    request_named(clips, bank, ns, alias, set);
}

fn request_weapon_aliases(
    clips: &mut ClipStore,
    bank: &SoundCatalog,
    registry: &WeaponRegistry,
    weapon: u32,
    set: &mut MatchRequests,
) -> usize {
    let sounds = registry.sounds_of(weapon);
    let mut n = 0usize;
    if let Some(aliases) = sounds {
        for alias in aliases.reachable_aliases() {
            n += 1;
            if let Some(ns) = registry.sound_namespace_for(weapon, alias) {
                request_named(clips, bank, ns, alias, set);
            }
        }
    }
    let mut seen = HashSet::new();
    for alias in registry.notetrack_sound_aliases_of(weapon) {
        if seen.insert(alias) {
            n += 1;
            if let Some(ns) = registry.sound_namespace_for(weapon, alias) {
                request_named(clips, bank, ns, alias, set);
            }
        }
    }
    n
}
