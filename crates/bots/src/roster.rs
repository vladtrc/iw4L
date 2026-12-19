use sim::{ClientId, LifeSequence};

use crate::brain::BotBrain;
use crate::brains::{DEFAULT_BRAIN, create_brain, resolve_brain_id};

pub const MAX_HOST_BOTS: u32 = 20;

const MAX_CLIENT_SLOTS: u32 = playerstate_iw4::PLAYER_CORPSE_ENTITY_BASE as u32;

const BOT_NAMES: [&str; 52] = [
    "contextrot",
    "t.me/contextrot",
    "mossy.exe",
    "xXAfterglowXx",
    "dad_on_wifi",
    "soupEnjoyer",
    "k1netic",
    "lastSlice",
    "n0vaKid",
    "grape_soda",
    "sleepyJules",
    "pixelPete",
    "cereal4dinner",
    "altTabAndy",
    "bennyFPS",
    "duckOnDeck",
    "mango_juice",
    "spareMouse",
    "justMika",
    "oatmilk97",
    "t0ast",
    "LowBattery",
    "lilOrbit",
    "raincheck_",
    "ctrlZed",
    "frostbyte88",
    "[LAN]lukas",
    "snackDealer",
    "whiffWizard",
    "bluejay_",
    "NotNowNate",
    "laggyLemon",
    "heyitsEm",
    "VelvetRush",
    "c0ffeeBreak",
    "tinyMonitor",
    "zippy_42",
    "oneMoreRound",
    "roofcat",
    "DizzyDylan",
    "pocketLint",
    "SundayCasual",
    "Ranger",
    "Crash",
    "Visor",
    "Ariel",
    "Nova",
    "Cipher",
    "Phantom",
    "Wyatt",
    "Toby",
    "Gryphon",
];

#[derive(Debug, Default)]
pub struct BotAddQueue(pub Vec<BotAddRequest>);

#[derive(Debug)]
pub struct BotAddRequest {
    pub count: u32,
    pub dummy: bool,
    pub side: Option<BotSide>,
    pub brain: Option<String>,
    pub name: Option<String>,
    pub class: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BotSide {
    Friendly,
    Enemy,
}

impl BotAddQueue {
    pub fn push(&mut self, count: u32) {
        self.0.push(BotAddRequest {
            count: count.max(1),
            dummy: false,
            side: None,
            brain: None,
            name: None,
            class: None,
        });
    }

    pub fn push_configured(&mut self, request: BotAddRequest) {
        self.0.push(request);
    }

    pub fn push_side(&mut self, count: u32, side: BotSide) {
        if count > 0 {
            self.0.push(BotAddRequest {
                count,
                dummy: false,
                side: Some(side),
                brain: None,
                name: None,
                class: None,
            });
        }
    }

    pub fn push_dummy(&mut self, count: u32) {
        self.0.push(BotAddRequest {
            count: count.max(1),
            dummy: true,
            side: None,
            brain: None,
            name: None,
            class: None,
        });
    }

    pub fn push_dummy_side(&mut self, count: u32, side: BotSide) {
        self.0.push(BotAddRequest {
            count: count.max(1),
            dummy: true,
            side: Some(side),
            brain: None,
            name: None,
            class: None,
        });
    }

    pub fn drain(&mut self) -> Vec<BotAddRequest> {
        core::mem::take(&mut self.0)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct BotHold(pub bool);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BotTpTarget {
    All,
    Id(ClientId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BotTpWhere {
    Absolute {
        origin: [f32; 3],
        yaw: Option<f32>,
        pitch: Option<f32>,
    },

    Above {
        height: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BotTpRequest {
    pub target: BotTpTarget,
    pub where_: BotTpWhere,
}

#[derive(Debug, Default)]
pub struct BotTpQueue(pub Vec<BotTpRequest>);

impl BotTpQueue {
    pub fn push(&mut self, request: BotTpRequest) {
        self.0.push(request);
    }

    pub fn drain(&mut self) -> Vec<BotTpRequest> {
        core::mem::take(&mut self.0)
    }
}

#[derive(Debug, Default)]
pub struct BotFireQueue(pub Vec<BotTpTarget>);

impl BotFireQueue {
    pub fn push(&mut self, target: BotTpTarget) {
        self.0.push(target);
    }

    pub fn drain(&mut self) -> Vec<BotTpTarget> {
        core::mem::take(&mut self.0)
    }
}

#[derive(Debug)]
pub struct BotSlot {
    pub id: ClientId,
    pub name: String,
    pub brain_id: String,
    pub account: sim::AccountId,
    pub brain: Option<Box<dyn BotBrain>>,
    pub joined: bool,
    pub class_picked_in: Option<LifeSequence>,
    pub class_picks: u32,
    pub fixed_class: Option<String>,
    pub side: Option<BotSide>,
}

#[derive(Debug)]
pub struct BotRoster {
    pub bots: Vec<BotSlot>,
    pub rules_filled: bool,
    pub next_client: u32,
    pub seed: u64,
    /// When set, all bots without a per-slot `fixed_class` spawn with this showcase class preset.
    pub locked_class: Option<String>,
}

impl Default for BotRoster {
    fn default() -> Self {
        let seed = std::env::var("IW4L_BOT_SEED")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0xb075_0001);
        let locked_class = std::env::var("IW4L_BOT_CLASS")
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        Self {
            bots: Vec::new(),
            rules_filled: false,

            next_client: 1,
            seed,
            locked_class,
        }
    }
}

impl BotRoster {
    pub fn is_bot(&self, id: ClientId) -> bool {
        self.bots.iter().any(|bot| bot.id == id)
    }

    // `taken` are the ids real clients already own. A bot minted onto one of
    // them *is* that client as far as the roster is concerned: `is_bot` claims
    // the player, and the slot is dead weight because no system can drive an
    // id someone else is already playing.
    pub fn add_bots(
        &mut self,
        count: u32,
        taken: &[ClientId],
        dummy: bool,
        side: Option<BotSide>,
    ) -> Vec<ClientId> {
        self.add_bot_request(
            &BotAddRequest {
                count,
                dummy,
                side,
                brain: None,
                name: None,
                class: None,
            },
            taken,
        )
    }

    pub fn add_bot_request(
        &mut self,
        request: &BotAddRequest,
        taken: &[ClientId],
    ) -> Vec<ClientId> {
        let room = MAX_HOST_BOTS.saturating_sub(self.bots.len() as u32);
        let count = request.count.min(room);
        let seed = self.seed;
        let requested_brain = request.brain.as_deref().unwrap_or(DEFAULT_BRAIN);
        let brain_id = if request.dummy {
            "dummy"
        } else {
            resolve_brain_id(requested_brain).unwrap_or_else(|| {
                diag::warn!(
                    Sim,
                    "bots: unknown brain `{requested_brain}`, falling back to `{DEFAULT_BRAIN}`"
                );
                DEFAULT_BRAIN
            })
        };
        let mut added = Vec::with_capacity(count as usize);
        for i in 0..count {
            let Some(id) = self.claim_id(taken) else {
                break;
            };
            let mut account = [0; 16];
            while account == [0; 16] {
                if let Err(error) = getrandom::fill(&mut account) {
                    diag::warn!(Sim, "bots: account identity creation failed: {error}");
                    return added;
                }
            }
            let brain_seed = seed ^ (u64::from(id.0) << 32) ^ u64::from(i);
            let brain = (!request.dummy).then(|| {
                create_brain(brain_id, brain_seed)
                    .expect("resolved brain_id must exist in registry")
            });
            let name = match &request.name {
                Some(custom) if count == 1 => custom.clone(),
                Some(custom) => format!("{custom}_{}", i + 1),
                None => {
                    let available: Vec<_> = BOT_NAMES
                        .iter()
                        .copied()
                        .filter(|name| !self.bots.iter().any(|bot| bot.name == *name))
                        .collect();
                    let random = u64::from_le_bytes(account[..8].try_into().unwrap());
                    if available.is_empty() {
                        format!("bot_{}", id.0)
                    } else {
                        available[(random % available.len() as u64) as usize].to_owned()
                    }
                }
            };
            self.bots.push(BotSlot {
                id,
                name,
                brain_id: brain_id.to_owned(),
                account: sim::AccountId(account),
                brain,
                joined: false,
                class_picked_in: None,
                class_picks: 0,
                fixed_class: request.class.clone(),
                side: request.side,
            });
            added.push(id);
        }
        added
    }

    fn claim_id(&mut self, taken: &[ClientId]) -> Option<ClientId> {
        for _ in 1..MAX_CLIENT_SLOTS {
            if !(1..MAX_CLIENT_SLOTS).contains(&self.next_client) {
                self.next_client = 1;
            }
            let id = ClientId(self.next_client);
            self.next_client += 1;
            if !taken.contains(&id) && !self.is_bot(id) {
                return Some(id);
            }
        }
        None
    }
}

pub fn default_class_index(seed: u64, client: ClientId, pick: u32) -> u8 {
    let mix = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(client.0).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add(u64::from(pick).wrapping_mul(0x94D0_49BB_1331_11EB));
    (mix >> 33) as u8
}
