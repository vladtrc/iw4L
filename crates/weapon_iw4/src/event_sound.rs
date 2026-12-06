#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WeaponDefEventSoundPair {
    pub world: usize,
    pub player: usize,
}

pub const ITEM_PICKUP: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0x50,
    player: 0x54,
};

pub const AMMO_PICKUP: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0x58,
    player: 0x5c,
};

pub const EMPTY_FIRE: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0x90,
    player: 0x94,
};

pub const RECHAMBER: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xa8,
    player: 0xac,
};

pub const RELOAD: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xb0,
    player: 0xb4,
};

pub const RELOAD_EMPTY: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xb8,
    player: 0xbc,
};

pub const RELOAD_START: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xc0,
    player: 0xc4,
};

pub const RELOAD_END: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xc8,
    player: 0xcc,
};

pub const ALT_SWITCH: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xe8,
    player: 0xec,
};

pub const RAISE: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xf0,
    player: 0xf4,
};

pub const FIRST_RAISE: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0xf8,
    player: 0xfc,
};

pub const PUTAWAY: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0x100,
    player: 0x104,
};

pub const PULLBACK: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0x64,
    player: 0x68,
};

pub const MELEE_SWIPE: WeaponDefEventSoundPair = WeaponDefEventSoundPair {
    world: 0x98,
    player: 0x9c,
};

pub const MELEE_HIT: usize = 0xa0;

pub const MELEE_MISS: usize = 0xa4;

pub const EV_RELOAD: i32 = 0x12;
pub const EV_RELOAD_FROM_EMPTY: i32 = 0x13;
pub const EV_RELOAD_START: i32 = 0x14;
pub const EV_RELOAD_END: i32 = 0x15;

pub fn begin_reload_event(facts: &crate::tick::WeaponCombatFacts, clip: i32) -> i32 {
    if facts.segmented_reload {
        EV_RELOAD_START
    } else {
        reload_insert_event(facts, clip)
    }
}

pub fn reload_insert_event(facts: &crate::tick::WeaponCombatFacts, clip: i32) -> i32 {
    if facts.weap_type == 0 && clip <= 0 {
        EV_RELOAD_FROM_EMPTY
    } else {
        EV_RELOAD
    }
}
