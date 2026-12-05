use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use assets::PreparedWeapons;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use entity_iw4::{EntityEventKind, LOCAL_SOUND_ENTITY};
use net::{CEntity, LocalPresentClient};

use crate::{
    Footstep, LandSound, PlayAlias, SoundBank, StepGait, WeaponSound, ent_from_number,
    footstep_aliases, gear_alias, gear_rattle_alias, land_aliases,
};

fn entity_event_sound(
    sound: On<net::EntityEventSound>,
    identities: Query<&CEntity>,
    local: Res<LocalPresentClient>,
    mut weapon_audio: crate::weapon_sounds::WeaponSoundOutput,
    adopted: Option<Res<net::LastAdoptedSnapshot>>,
    mut play: MessageWriter<crate::AliasCommand>,
) {
    let event = sound.event.event;
    if event == EntityEventKind::STOPSOUNDS {
        if let Some(snd_ent) = ent_from_number(sound.event.payload.number) {
            match sound.event.payload.event_parm {
                0 => {
                    play.write(crate::AliasCommand::StopEntity { snd_ent });
                }
                value @ 1..=64 => {
                    play.write(crate::AliasCommand::StopEntityChannel {
                        snd_ent,
                        channel: asset_audio::ChannelKey {
                            namespace: asset_core::FamilyId::IW4,
                            id: (value - 1) as u32,
                        },
                    });
                }
                _ => {}
            }
        }
        return;
    }
    if matches!(
        event,
        EntityEventKind::SOUND_ALIAS | EntityEventKind::SOUND_ALIAS_AS_MASTER
    ) {
        play_cs_sound_alias(
            &sound.event,
            Some(crate::AudioEvent::from_entity(
                sound.entity,
                &sound.event,
                0,
            )),
            adopted.as_deref(),
            &mut play,
        );
        return;
    }
    if event == EntityEventKind::MISSILE_REMOTE_BOOST {
        let linked = adopted.as_deref().and_then(|snapshot| {
            snapshot
                .next()
                .or(snapshot.snap.as_deref())?
                .meta
                .for_client(local.0)?
                .remote_missile
        });
        if linked.is_some_and(|link| {
            link.entnum == sound.event.payload.number
                && link.projectile.0 == sound.event.payload.correlation
                && link.unlink_at_ms.is_none()
        }) {
            play.write(crate::AliasCommand::Play(PlayAlias {
                event: Some(crate::AudioEvent::from_entity(
                    sound.entity,
                    &sound.event,
                    0,
                )),
                namespace: asset_core::FamilyId::IW4,
                alias: "trophy_explode".into(),
                fallback: None,
                origin_inches: None,
                snd_ent: None,
            }));
        }
        return;
    }
    let Ok(identity) = identities.get(sound.entity) else {
        diag::warn!(
            Audio,
            "audio: entity sound has no CEntity identity (typed gap)"
        );
        return;
    };
    let player_view = identity.client() == Some(local.0);
    if !matches!(
        event,
        EntityEventKind::ITEM_PICKUP
            | EntityEventKind::AMMO_PICKUP
            | EntityEventKind::NOAMMO
            | EntityEventKind::RELOAD
            | EntityEventKind::RELOAD_FROM_EMPTY
            | EntityEventKind::RELOAD_START
            | EntityEventKind::RELOAD_END
            | EntityEventKind::RAISE_WEAPON
            | EntityEventKind::FIRST_RAISE_WEAPON
            | EntityEventKind::PUTAWAY_WEAPON
            | EntityEventKind::WEAPON_ALT
            | EntityEventKind::PULLBACK_WEAPON
            | EntityEventKind::PREP_OFFHAND
            | EntityEventKind::USE_OFFHAND
            | EntityEventKind::DETONATE
            | EntityEventKind::RECHAMBER_WEAPON
            | EntityEventKind::MELEE_SWIPE
            | EntityEventKind::MELEE_HIT
            | EntityEventKind::MELEE_MISS
    ) {
        diag::warn!(
            Audio,
            "audio: entity sound event {} has no handler (typed gap)",
            event.0
        );
        return;
    }
    weapon_audio.write_event(&sound, identity, player_view);
}

fn play_cs_sound_alias(
    payload: &net::DispatchedEntityEvent,
    event: Option<crate::AudioEvent>,
    adopted: Option<&net::LastAdoptedSnapshot>,
    play: &mut MessageWriter<crate::AliasCommand>,
) {
    let index = u8::try_from(payload.payload.event_parm).unwrap_or(0);
    let Some(alias) = adopted.and_then(|snap| snap.sound_alias_name(index).map(str::to_owned))
    else {
        diag::warn!(
            Audio,
            "audio: EV_SOUND_ALIAS CS index {index} is unresolved (typed gap)"
        );
        return;
    };
    let local = payload.payload.number == LOCAL_SOUND_ENTITY;
    diag::event!(
        Audio,
        Debug,
        "cs_sound",
        "audio: cs sound `{alias}` local={local}"
    );
    let (namespace, alias) = alias
        .split_once(':')
        .and_then(|(ns, name)| asset_core::FamilyId::parse(ns).map(|ns| (ns, name.to_owned())))
        .unwrap_or((asset_core::FamilyId::IW4, alias));
    let sound = PlayAlias {
        event,
        namespace,
        alias,
        fallback: None,
        origin_inches: (!local).then_some(payload.payload.origin),
        snd_ent: if local {
            None
        } else {
            ent_from_number(payload.payload.number)
        },
    };
    play.write(if payload.event == EntityEventKind::SOUND_ALIAS_AS_MASTER {
        crate::AliasCommand::PlayAsMaster(sound)
    } else {
        crate::AliasCommand::Play(sound)
    });
}

fn movement_sound(
    sound: On<net::EntityMovementSound>,
    identities: Query<&CEntity>,
    presentation: net::LocalPresentation,
    mut footsteps: MessageWriter<Footstep>,
    mut gear: MessageWriter<WeaponSound>,
    mut play: MessageWriter<crate::AliasCommand>,
    mut land: MessageWriter<LandSound>,
) {
    let Ok(identity) = identities.get(sound.entity) else {
        diag::warn!(
            Audio,
            "audio: movement sound has no CEntity identity (typed gap)"
        );
        return;
    };
    let player_view = identity.client() == Some(presentation.local.0);
    let quieter = identity
        .client()
        .and_then(|id| presentation.presented.player(id))
        .is_some_and(|ps| (ps.perks[0] & playerstate_iw4::PERK_QUIETER) != 0);
    let selective_hearing = presentation
        .presented
        .player(presentation.local.0)
        .is_some_and(|ps| ps.perks[0] & playerstate_iw4::PERK_SELECTIVEHEARING != 0);
    let allied = presentation.presented.snapshot().is_some_and(|snapshot| {
        let listener = snapshot
            .meta
            .for_client(presentation.local.0)
            .map(|meta| meta.client_state_team);
        let emitter = identity
            .client()
            .and_then(|id| snapshot.meta.for_client(id))
            .map(|meta| meta.client_state_team);
        listener.is_some_and(|team| team != 0 && emitter == Some(team))
    });
    let volume_scale = if !selective_hearing {
        1.0
    } else if player_view || allied {
        0.25
    } else {
        4.0
    };
    let origin_inches = (!player_view).then_some(sound.event.payload.origin);
    if let Some(index) = sound.event.event.landing_surface_index() {
        let surface_flags = (index as u32) << 20;
        let (alias, fallback) = land_aliases(surface_flags, player_view, quieter);
        land.write(LandSound {
            sound: crate::messages::SurfaceSound {
                volume_scale,
                event: Some(crate::AudioEvent::from_entity(
                    sound.entity,
                    &sound.event,
                    0,
                )),
                alias,
                fallback,
                origin_inches,
                snd_ent: Some(u32::from(identity.number())),
            },
        });
        return;
    }
    match sound.event.event {
        EntityEventKind::FOOTSTEP_SPRINT
        | EntityEventKind::FOOTSTEP_RUN
        | EntityEventKind::FOOTSTEP_WALK
        | EntityEventKind::FOOTSTEP_PRONE
        | EntityEventKind::JUMP => {}
        EntityEventKind::MANTLE => {
            let alias = gear_alias(player_view).to_owned();
            let fallback = player_view.then(|| gear_alias(false).to_owned());
            play.write(crate::AliasCommand::Play(PlayAlias {
                event: Some(crate::AudioEvent::from_entity(
                    sound.entity,
                    &sound.event,
                    0,
                )),
                namespace: asset_core::FamilyId::IW4,
                alias,
                fallback,
                origin_inches,
                snd_ent: Some(u32::from(identity.number())),
            }));
            return;
        }
        _ => unreachable!("EntityMovementSound must carry a movement event"),
    }
    let gait = match sound.event.event {
        EntityEventKind::FOOTSTEP_SPRINT => StepGait::Sprint,

        EntityEventKind::FOOTSTEP_RUN | EntityEventKind::JUMP => StepGait::Run,
        EntityEventKind::FOOTSTEP_WALK => StepGait::Walk,
        EntityEventKind::FOOTSTEP_PRONE => StepGait::Prone,
        _ => unreachable!("footstep arm is only the four EV_FOOTSTEP_* values plus EV_JUMP"),
    };
    let surface_flags = u32::from(sound.event.payload.surf_type) << 20;
    let (alias, fallback) = footstep_aliases(gait, surface_flags, player_view, quieter);
    footsteps.write(Footstep {
        sound: crate::messages::SurfaceSound {
            volume_scale,
            event: Some(crate::AudioEvent::from_entity(
                sound.entity,
                &sound.event,
                0,
            )),
            alias,
            fallback,
            origin_inches,
            snd_ent: Some(u32::from(identity.number())),
        },
    });
    gear.write(WeaponSound {
        event: Some(crate::AudioEvent::from_entity(
            sound.entity,
            &sound.event,
            1,
        )),
        namespace: asset_core::FamilyId::IW4,
        alias: gear_rattle_alias(gait, player_view).to_owned(),
        origin_inches,
        snd_ent: Some(u32::from(identity.number())),
    });
}

pub(crate) fn register_entity_event_audio(app: &mut App) {
    app.add_observer(entity_event_sound)
        .add_observer(movement_sound)
        .add_observer(grenade_contact);
}

#[derive(Clone, Debug)]
enum NotetrackSound {
    Bound(usize),
    Unbound(String),
}

#[derive(Clone, Debug)]
struct BoundNotetrack {
    sound: Option<NotetrackSound>,
    rumble: Option<Result<Arc<crate::rumble::Rumble>, String>>,
    rumble_alias: Option<String>,
}

fn direct_rumble_action(
    bank: &asset_audio::SoundCatalog,
    namespace: asset_core::FamilyId,
    note: &str,
) -> Option<BoundNotetrack> {
    bank.rawfile_bytes_in(namespace, &format!("rumble/{note}"))?;
    Some(BoundNotetrack {
        sound: None,
        rumble: Some(crate::rumble::Rumble::prepare(bank, namespace, note)),
        rumble_alias: Some(if namespace == asset_core::FamilyId::IW4 {
            note.to_owned()
        } else {
            format!("{}:{note}", namespace.as_str())
        }),
    })
}

fn bind_direct_rumbles(
    bank: &asset_audio::SoundCatalog,
    namespaces: impl IntoIterator<Item = asset_core::FamilyId>,
) -> HashMap<asset_core::FamilyId, HashMap<String, BoundNotetrack>> {
    let mut direct_actions: HashMap<_, HashMap<_, _>> = HashMap::new();
    for namespace in namespaces {
        for (name, bytes) in bank.rawfiles_in(namespace) {
            let Some(note) = name.strip_prefix("rumble/") else {
                continue;
            };
            if bytes.starts_with(b"RUMBLE\\")
                && let Some(action) = direct_rumble_action(bank, namespace, note)
            {
                direct_actions
                    .entry(namespace)
                    .or_default()
                    .insert(note.to_ascii_lowercase(), action);
            }
        }
    }
    direct_actions
}

#[derive(Resource, Default)]
pub(crate) struct NotetrackSoundTable {
    owner: Option<(
        Arc<asset_audio::SoundCatalog>,
        Arc<asset_game::WeaponRegistry>,
    )>,
    actions: HashMap<(u32, String), BoundNotetrack>,
    direct_actions: HashMap<asset_core::FamilyId, HashMap<String, BoundNotetrack>>,
    reported: HashSet<(u32, String)>,
}

impl NotetrackSoundTable {
    fn owns(
        &self,
        bank: &Arc<asset_audio::SoundCatalog>,
        weapons: &Arc<asset_game::WeaponRegistry>,
    ) -> bool {
        self.owner
            .as_ref()
            .is_some_and(|(b, w)| Arc::ptr_eq(b, bank) && Arc::ptr_eq(w, weapons))
    }

    fn bind(
        bank: &Arc<asset_audio::SoundCatalog>,
        weapons: &Arc<asset_game::WeaponRegistry>,
    ) -> Self {
        let mut actions = HashMap::new();
        let mut unbound = 0usize;
        let mut rumbles = HashMap::new();
        let mut namespaces = HashSet::new();
        for weapon in 1..=weapons.len() as u32 {
            let Some(namespace) =
                weapons.component_namespace_of(weapon, asset_game::WeaponComponent::Sound)
            else {
                continue;
            };
            namespaces.insert(namespace);
            for (note, action) in weapons.notetrack_actions_of(weapon) {
                let sound = action.sound_alias.as_deref().map(|alias| {
                    match weapons
                        .sound_namespace_for(weapon, alias)
                        .and_then(|namespace| bank.index_in(namespace, alias))
                    {
                        Some(index) => NotetrackSound::Bound(index),
                        None => {
                            unbound += 1;
                            NotetrackSound::Unbound(alias.to_owned())
                        }
                    }
                });
                actions.insert(
                    (weapon, note.to_owned()),
                    BoundNotetrack {
                        sound,
                        rumble_alias: action.rumble_alias.as_ref().map(|alias| {
                            if namespace == asset_core::FamilyId::IW4 {
                                alias.clone()
                            } else {
                                format!("{}:{alias}", namespace.as_str())
                            }
                        }),
                        rumble: action.rumble_alias.as_ref().map(|alias| {
                            rumbles
                                .entry((namespace, alias.clone()))
                                .or_insert_with(|| {
                                    crate::rumble::Rumble::prepare(bank, namespace, alias)
                                })
                                .clone()
                        }),
                    },
                );
            }
        }
        for ((namespace, alias), rumble) in &rumbles {
            if let Err(error) = rumble {
                diag::info!(
                    Audio,
                    "audio: notetrack catalog gap: {namespace:?} rumble `{alias}`: {error}"
                );
            }
        }
        let direct_actions = bind_direct_rumbles(bank, namespaces);
        diag::info!(
            Audio,
            "audio: viewmodel notetracks bound to the sound bank: actions={} unbound_sounds={unbound} rumbles={} refused_rumbles={}",
            actions.len(),
            rumbles.len(),
            rumbles.values().filter(|value| value.is_err()).count()
        );
        Self {
            owner: Some((Arc::clone(bank), Arc::clone(weapons))),
            actions,
            direct_actions,
            reported: HashSet::new(),
        }
    }

    fn report_once(&mut self, weapon: u32, note: &str, message: impl FnOnce() -> String) {
        if self.reported.insert((weapon, note.to_owned())) {
            diag::warn!(Audio, "{}", message());
        }
    }
}

pub(crate) fn bind_notetrack_sounds(
    bank: Option<Res<SoundBank>>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    mut table: ResMut<NotetrackSoundTable>,
) {
    let (Some(bank), Some(weapons)) = (bank, weapons) else {
        if table.owner.is_some() {
            *table = NotetrackSoundTable::default();
        }
        return;
    };
    if table.owns(&bank.0, weapons.registry()) {
        return;
    }
    *table = NotetrackSoundTable::bind(&bank.0, weapons.registry());
}

pub(crate) fn play_viewmodel_notetrack_messages(
    mut notes: MessageReader<crate::ViewmodelNotetracks>,
    presentation: net::LocalPresentation,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    bank: Option<Res<SoundBank>>,
    mut table: ResMut<NotetrackSoundTable>,
    mut output: MessageWriter<crate::BoundWeaponSound>,
    mut rumbles: MessageWriter<crate::rumble::PlayRumble>,
) {
    static KILLCAM_GAIN: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    let bound_bank = bank
        .as_deref()
        .zip(weapons.as_deref())
        .filter(|(bank, weapons)| table.owns(&bank.0, weapons.registry()))
        .map(|(bank, _)| Arc::clone(&bank.0));
    for batch in notes.read() {
        let viewer = presentation.local.0;
        if batch.client != viewer {
            continue;
        }
        let Some(snapshot) = presentation.snapshot() else {
            continue;
        };
        let Some(meta) = snapshot.meta.for_client(viewer) else {
            continue;
        };
        let killcam = meta.killcam_hud.is_some();
        if crate::event::viewmodel_life(snapshot, viewer) != Some(batch.life) {
            continue;
        }
        if batch.discarded != 0 {
            diag::warn!(
                Audio,
                "audio: discarded {} viewmodel notetracks beyond frame budget",
                batch.discarded
            );
        }
        let volume_scale = if killcam {
            *KILLCAM_GAIN.get_or_init(|| {
                std::env::var("IW4L_KILLCAM_VIEWMODEL_GAIN")
                    .ok()
                    .and_then(|gain| gain.parse::<f32>().ok())
                    .filter(|gain| gain.is_finite() && (1.0..=4.0).contains(gain))
                    .unwrap_or(1.0)
            })
        } else {
            1.0
        };
        for record in &batch.records {
            apply_viewmodel_notetrack(
                batch.weapon,
                record,
                bound_bank.as_deref(),
                &mut table,
                &mut output,
                &mut rumbles,
                volume_scale,
            );
        }
    }
}

fn apply_viewmodel_notetrack(
    weapon: u32,
    record: &crate::ViewmodelNotetrack,
    bank: Option<&asset_audio::SoundCatalog>,
    table: &mut NotetrackSoundTable,
    output: &mut MessageWriter<crate::BoundWeaponSound>,
    rumbles: &mut MessageWriter<crate::rumble::PlayRumble>,
    volume_scale: f32,
) {
    let note = record.name.as_str();
    if note.eq_ignore_ascii_case("end") {
        return;
    }
    if note.eq_ignore_ascii_case("NVG_on_powerup") || note.eq_ignore_ascii_case("NVG_off_powerdown")
    {
        table.report_once(weapon, note, || {
            format!("audio: NVG notetrack `{note}` has no cgMedia alias (typed gap)")
        });
    }
    let Some(bank) = bank else {
        table.report_once(weapon, note, || {
            format!("audio: notetrack `{note}` dropped — notetracks are not bound to the installed sound bank")
        });
        return;
    };
    let key = (weapon, note.to_ascii_lowercase());
    let action = table
        .actions
        .get(&key)
        .or_else(|| {
            let namespace = table
                .owner
                .as_ref()?
                .1
                .component_namespace_of(weapon, asset_game::WeaponComponent::Sound)?;
            table.direct_actions.get(&namespace)?.get(key.1.as_str())
        })
        .cloned();
    let Some(action) = action else {
        table.report_once(weapon, note, || {
            format!("audio: notetrack `{note}` has no sound or rumble mapping")
        });
        return;
    };
    if let Some(rumble) = &action.rumble {
        match rumble {
            Ok(rumble) => {
                rumbles.write(crate::rumble::PlayRumble {
                    alias: action.rumble_alias.clone(),
                    bank_revision: bank.revision(),
                    rumble: Arc::clone(rumble),
                });
            }
            Err(error) => table.report_once(weapon, note, || {
                format!("audio: notetrack `{note}` rumble refused: {error}")
            }),
        }
    }
    match action.sound {
        Some(NotetrackSound::Bound(index)) => {
            diag::debug!(Audio, "viewmodel sound: weapon={weapon} note=`{note}`");
            output.write(crate::BoundWeaponSound {
                event: Some(record.event),
                bank_revision: bank.revision(),
                index,
                origin_inches: None,
                snd_ent: Some(crate::SND_ENT_LOCAL),
                volume_scale,
            });
        }
        Some(NotetrackSound::Unbound(alias)) => {
            table.report_once(weapon, note, || {
                format!(
                    "audio: notetrack `{note}` sound `{alias}` is not in the sound bank (refused when bound)"
                )
            });
        }
        None if action.rumble.is_none() => {
            table.report_once(weapon, note, || {
                format!("audio: notetrack `{note}` has no sound or rumble mapping")
            });
        }
        None => {}
    }
}

fn grenade_contact(
    contact: On<net::EntityGrenadeContact>,
    weapons: Option<Res<frame::FrameValue<PreparedWeapons>>>,
    bank: Option<Res<SoundBank>>,
    mut output: MessageWriter<WeaponSound>,
) {
    let payload = &contact.event.payload;
    let surf = usize::from(payload.surf_type);
    let Some((namespace, alias)) = weapons.as_deref().and_then(|weapons| {
        let bank = bank.as_deref()?;
        let alias = weapons
            .registry()
            .bounce_sound_alias(payload.weapon, surf, &bank.0)?;
        let namespace = weapons
            .registry()
            .sound_namespace_for(payload.weapon, alias)?;
        Some((namespace, alias))
    }) else {
        diag::warn!(
            Audio,
            "audio: grenade bounce alias for eventParm {} is unavailable (typed gap)",
            payload.event_parm
        );
        return;
    };
    output.write(WeaponSound {
        event: Some(crate::AudioEvent::from_entity(
            contact.entity,
            &contact.event,
            0,
        )),
        namespace,
        alias: alias.to_owned(),
        origin_inches: Some(payload.origin),
        snd_ent: ent_from_number(payload.number),
    });
}
