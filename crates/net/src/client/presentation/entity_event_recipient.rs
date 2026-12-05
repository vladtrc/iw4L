use crate::client::presentation::entities::CEntityId;
use entity_iw4::{EntityEventAction, EntityEventKind, entity_event_action};

pub(crate) fn recipient(event: EntityEventKind, live: Option<CEntityId>) -> Option<CEntityId> {
    if matches!(
        entity_event_action(event),
        Ok(EntityEventAction::Explosion | EntityEventAction::PhysicsSphere)
    ) {
        return Some(CEntityId::PLACEHOLDER);
    }
    live.or_else(|| without_centity(event).then_some(CEntityId::PLACEHOLDER))
}

fn without_centity(event: EntityEventKind) -> bool {
    matches!(
        entity_event_action(event),
        Ok(EntityEventAction::PlayFx | EntityEventAction::Obituary | EntityEventAction::Rumble)
    ) || event == EntityEventKind::PLAY_RUMBLE_ON_POS
        || event == EntityEventKind::MISSILE_REMOTE_BOOST
        || event == EntityEventKind::STOPSOUNDS
        || event == EntityEventKind::SOUND_ALIAS
        || event == EntityEventKind::SOUND_ALIAS_AS_MASTER
}
