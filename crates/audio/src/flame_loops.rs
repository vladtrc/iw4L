use std::collections::HashMap;

use asset_game::WeaponSoundSlot;
use frame::FrameState;
use net::NetState;

use crate::backend::AudioScope;
use crate::sources::{DesiredSource, SourceKey};
use crate::{AudioRuntime, AudioState};

const STREAM_GRACE_SECS: f32 = 0.25;

#[derive(Default)]
pub(crate) struct FlameStream {
    weapon: u32,
    player_view: bool,
    origin_inches: [f32; 3],
    last_fire: f32,
    pub source: Option<DesiredSource>,
}

#[derive(Default)]
pub(crate) struct FlameStreams {
    pub streams: HashMap<net::CEntityId, FlameStream>,
}

impl FlameStreams {
    pub(crate) fn remove(&mut self, id: net::CEntityId, runtime: &AudioRuntime) {
        if let Some(stream) = self.streams.remove(&id)
            && let Some(source) = stream.source
        {
            runtime.stop_source(source.key);
        }
    }

    pub(crate) fn clear(&mut self, runtime: &AudioRuntime) {
        for (_, stream) in self.streams.drain() {
            if let Some(source) = stream.source {
                runtime.stop_source(source.key);
            }
        }
    }
}

fn slot_pair(
    player_view: bool,
    world: WeaponSoundSlot,
    player: WeaponSoundSlot,
) -> [WeaponSoundSlot; 2] {
    if player_view {
        [player, world]
    } else {
        [world, player]
    }
}

pub(crate) fn update(
    frame: &FrameState,
    net: &NetState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    if audio.sound_bank.is_none() || weapons.is_none() {
        for _ in audio.flame_fires.read(&mut audio.flame_fire_cursor) {}
        audio.flame_streams.clear(runtime);
        return;
    }
    audio.flame_streams.streams.retain(|id, stream| {
        if net.centity_slots.contains_id(*id) {
            true
        } else {
            if let Some(source) = stream.source.take() {
                runtime.stop_source(source.key);
            }
            false
        }
    });
    let fires: Vec<_> = audio
        .flame_fires
        .read(&mut audio.flame_fire_cursor)
        .cloned()
        .collect();
    let now = frame.time.elapsed_secs();
    for entry in net.centity_slots.iter_entries() {
        let entity = entry.id;
        let number = u32::from(entry.identity.number());
        let had_stream = audio.flame_streams.streams.contains_key(&entity);
        if !had_stream && !fires.iter().any(|fire| fire.entity == entity) {
            continue;
        }
        let stream = audio.flame_streams.streams.entry(entity).or_default();
        for fire in fires.iter().filter(|fire| fire.entity == entity) {
            if stream.weapon != fire.weapon {
                if let Some(source) = stream.source.take() {
                    runtime.stop_source(source.key);
                }
                *stream = FlameStream {
                    weapon: fire.weapon,
                    player_view: fire.player_view,
                    origin_inches: fire.origin_inches,
                    last_fire: now,
                    source: None,
                };
                crate::weapon_sounds::write_slots(
                    weapons,
                    audio.sound_bank.as_ref(),
                    &mut audio.weapon_sounds,
                    stream.weapon,
                    slot_pair(
                        stream.player_view,
                        WeaponSoundSlot::FireStart,
                        WeaponSoundSlot::FireStartPlayer,
                    ),
                    (!stream.player_view).then_some(stream.origin_inches),
                    Some(number),
                );
            }
            stream.player_view = fire.player_view;
            stream.origin_inches = fire.origin_inches;
            stream.last_fire = now;
        }
        if now - stream.last_fire > STREAM_GRACE_SECS {
            crate::weapon_sounds::write_slots(
                weapons,
                audio.sound_bank.as_ref(),
                &mut audio.weapon_sounds,
                stream.weapon,
                slot_pair(
                    stream.player_view,
                    WeaponSoundSlot::FireStop,
                    WeaponSoundSlot::FireStopPlayer,
                ),
                (!stream.player_view).then_some(stream.origin_inches),
                Some(number),
            );
            audio.flame_streams.remove(entity, runtime);
            continue;
        }
        if stream.source.is_none()
            && let Some(cue) = crate::weapon_sounds::source_cue(
                weapons,
                audio.sound_bank.as_ref(),
                runtime,
                stream.weapon,
                slot_pair(
                    stream.player_view,
                    WeaponSoundSlot::FireLoop,
                    WeaponSoundSlot::FireLoopPlayer,
                ),
                number,
            )
        {
            stream.source = Some(DesiredSource {
                key: SourceKey {
                    scope: AudioScope::Match,
                    object: entity.to_bits(),
                    slot: 8,
                },
                version: 1,
                cue,
                origin_inches: None,
                start_frame: runtime.audio_frame(),
                gain: 1.0,
                rate: 1.0,
                audible: true,
            });
        }
        if let Some(source) = stream.source.as_mut() {
            source.origin_inches = (!stream.player_view).then_some(stream.origin_inches);
        }
    }
}
