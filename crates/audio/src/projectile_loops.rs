use std::collections::{HashMap, HashSet};

use net::NetState;

use crate::AudioState;
use crate::backend::AudioScope;
use crate::runtime::AudioRuntime;
use crate::sources::{DesiredSource, SourceCueRequest, SourceKey};

pub(crate) struct ProjectileLoop {
    weapon: u32,
    pub source: DesiredSource,
}

#[derive(Default)]
pub(crate) struct ProjectileLoops {
    pub loops: HashMap<net::CEntityId, ProjectileLoop>,
}

impl ProjectileLoops {
    pub(crate) fn remove(&mut self, id: net::CEntityId, runtime: &AudioRuntime) {
        if let Some(entry) = self.loops.remove(&id) {
            runtime.stop_source(entry.source.key);
        }
    }

    pub(crate) fn clear(&mut self, runtime: &AudioRuntime) {
        for (_, entry) in self.loops.drain() {
            runtime.stop_source(entry.source.key);
        }
    }
}

pub(crate) fn update(
    net: &NetState,
    audio: &mut AudioState,
    weapons: Option<&assets::PreparedWeapons>,
) {
    let Some(runtime) = audio.runtime.as_ref() else {
        return;
    };
    let Some(bound) = weapons.map(|weapons| weapons.bound()) else {
        audio.projectile_loops.clear(runtime);
        return;
    };
    let at_time = if net.frame_clock.started() {
        net.frame_clock.time()
    } else {
        net.presented.tick().map(sim::level_time_ms).unwrap_or(0)
    };
    let mut live_ids = HashSet::new();
    for (entity, motion, identity, _) in net.centity_slots.iter_projectiles() {
        live_ids.insert(entity);
        let number = identity.map(|identity| identity.number());
        let origin = Some(
            match number.and_then(|number| net.presented.projectile(number)) {
                Some(projectile) => net.presented.projectile_origin_at(projectile, at_time),
                None => motion.origin_at(at_time),
            },
        );
        if let Some(current) = audio.projectile_loops.loops.get_mut(&entity) {
            if current.weapon == motion.weapon {
                current.source.origin_inches = origin;
                continue;
            }
            audio.projectile_loops.remove(entity, runtime);
        }
        let Some(bank) = audio.sound_bank.as_ref() else {
            continue;
        };
        let Some((namespace, alias)) = bound.registry().weapon_sound_key(
            motion.weapon,
            asset_game::WeaponSoundSlot::Projectile,
            &bank.0,
        ) else {
            continue;
        };
        let Some(cue) = runtime.source_cue(SourceCueRequest {
            bank: bank.0.clone(),
            namespace,
            alias: alias.into(),
            emitter: number.map(u32::from),
            scope: AudioScope::Match,
            group: None,
        }) else {
            continue;
        };
        audio.projectile_loops.loops.insert(
            entity,
            ProjectileLoop {
                weapon: motion.weapon,
                source: DesiredSource {
                    key: SourceKey {
                        scope: AudioScope::Match,
                        object: entity.to_bits(),
                        slot: 7,
                    },
                    version: 1,
                    cue,
                    origin_inches: origin,
                    start_frame: runtime.audio_frame(),
                    gain: 1.0,
                    rate: 1.0,
                    audible: true,
                },
            },
        );
    }
    audio.projectile_loops.loops.retain(|id, entry| {
        if live_ids.contains(id) {
            true
        } else {
            runtime.stop_source(entry.source.key);
            false
        }
    });
}
