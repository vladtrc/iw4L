use frame::clock::prelude::*;
use frame::{FrameState, RuntimeRole};

use crate::{MasterLaunchIntent, NetState};

pub struct NetPlugin {
    pub role: RuntimeRole,
}

impl NetPlugin {
    pub const fn listen() -> Self {
        Self {
            role: RuntimeRole::Listen,
        }
    }

    pub const fn dedicated() -> Self {
        Self {
            role: RuntimeRole::Dedicated,
        }
    }

    pub const fn client() -> Self {
        Self {
            role: RuntimeRole::Client,
        }
    }

    pub const fn replay() -> Self {
        Self {
            role: RuntimeRole::Replay,
        }
    }

    pub fn init(&self, frame: &mut FrameState, master_launch_intent: MasterLaunchIntent) -> NetState {
        frame.role = self.role;
        frame.time_fixed = Time::<Fixed>::from_hz(crate::authority::inbox::AUTHORITY_HZ);
        NetState::new(self.role, master_launch_intent)
    }
}
