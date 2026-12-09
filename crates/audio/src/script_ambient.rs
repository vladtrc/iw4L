use net::NetState;

use crate::AudioState;
use crate::SoundClass;
use crate::aliases::namespace_alias;
use crate::ambient::MAP_BED_SLOT;
use crate::cue::CueHandle;
use crate::cue_execution::CueTrigger;
use crate::playback::trigger_tracked_faded_cue;

#[derive(Default)]
pub(crate) struct ScriptAmbientPlayback {
    target: Option<(bool, sim::ScriptAmbient)>,
    started: bool,
    voices: Vec<CueHandle>,
}

pub(crate) fn update_script_ambient(
    net: &NetState,
    audio: &mut AudioState,
    loading: Option<&assets::LoadingScreen>,
) {
    audio.script_ambient.voices.retain(CueHandle::active);
    if !audio.ready.0.is_ready() || loading.is_some_and(|screen| !screen.is_complete()) {
        return;
    }
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(snapshot) = net.presented.snapshot() else {
        return;
    };
    let local = net.local_present_client.0;
    let ac130 = net
        .presented
        .player(local)
        .is_some_and(|ps| ps.other_flags & playerstate_iw4::other_flags::AC130 != 0);
    let plan = if ac130 {
        snapshot.meta.objectives.ac130_ambient.as_ref()
    } else {
        snapshot.meta.objectives.ambient.as_ref()
    };
    let now = runtime.audio_frame();
    let Some(plan) = plan.filter(|plan| plan.valid()) else {
        if audio.script_ambient.target.take().is_some() {
            for handle in &audio.script_ambient.voices {
                handle.release(now, 0);
            }
        }
        audio.script_ambient.started = false;
        return;
    };
    let frames = plan.end_ms.saturating_sub(net.frame_clock.time()).max(0) as u64
        * u64::from(crate::render_core::SAMPLE_RATE)
        / 1000;
    audio
        .map_sources
        .desired
        .retain(|source| source.key.slot != MAP_BED_SLOT);
    let selected = (ac130, plan.clone());
    if audio.script_ambient.target.as_ref() != Some(&selected) {
        let same_source = audio
            .script_ambient
            .target
            .as_ref()
            .is_some_and(|(mode, old)| {
                *mode == ac130
                    && old
                        .alias
                        .as_ref()
                        .zip(plan.alias.as_ref())
                        .is_some_and(|(old, new)| old.eq_ignore_ascii_case(new))
            });
        let retained = same_source
            && audio
                .script_ambient
                .voices
                .last()
                .is_some_and(|handle| handle.fade_to(now, 1.0, frames));
        if !retained {
            for handle in &audio.script_ambient.voices {
                handle.release(now, frames);
            }
        }
        audio.script_ambient.started = retained;
        audio.script_ambient.target = Some(selected);
    }
    let Some(alias) = plan
        .alias
        .as_ref()
        .filter(|_| !audio.script_ambient.started)
    else {
        return;
    };
    let Some(bank) = audio.sound_bank.as_ref() else {
        return;
    };
    if audio.script_ambient.voices.len() == 2 {
        let oldest = audio.script_ambient.voices.remove(0);
        oldest.release(now, 0);
    }
    let (namespace, name) = namespace_alias(alias);
    let handle = trigger_tracked_faded_cue(
        runtime,
        &mut audio.cue_feedback,
        CueTrigger {
            force_master: false,
            event: None,
            bank: bank.0.clone(),
            namespace,
            alias: name.into(),
            bound: None,
            origin_inches: None,
            emitter: None,
            class: SoundClass::Ambience,
            pitch_scale: (f32::from(plan.rate_percent) / 100.0).max(0.01),
            volume_scale: 1.0,
            fallbacks: Vec::new(),
        },
        frames,
    );
    audio.script_ambient.voices.push(handle);
    audio.script_ambient.started = true;
}
