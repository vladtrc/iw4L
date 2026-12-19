use sim::ClientId;

use crate::transport::wire::{WireError, WireReader, WireWriter};

pub const SVC_PLAY_LOCAL: u8 = 0x70;

pub const SVC_STOP_LOCAL: u8 = 0x68;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvcSound {
    pub stop: bool,

    pub index: u8,
}

impl SvcSound {
    pub fn play(index: u8) -> Self {
        Self { stop: false, index }
    }

    pub fn stop(index: u8) -> Self {
        Self { stop: true, index }
    }

    pub fn tag(self) -> u8 {
        if self.stop {
            SVC_STOP_LOCAL
        } else {
            SVC_PLAY_LOCAL
        }
    }

    pub fn from_tag(tag: u8, index: u8) -> Result<Self, WireError> {
        match tag {
            SVC_PLAY_LOCAL => Ok(Self::play(index)),
            SVC_STOP_LOCAL => Ok(Self::stop(index)),
            _ => Err(WireError::Malformed("svc sound tag is not 'p' or 'h'")),
        }
    }
}

#[derive(Debug, Default)]
pub struct PendingSvcSounds {
    indexed: Vec<(ClientId, SvcSound)>,

    pub stranded: u64,
}

impl PendingSvcSounds {
    pub fn adopt_sounds(&mut self, effects: &[sim::PendingLocalSound]) {
        for sound in effects.iter().cloned() {
            if sound.alias_index == 0 {
                continue;
            }
            let svc = if sound.stop {
                SvcSound::stop(sound.alias_index)
            } else {
                SvcSound::play(sound.alias_index)
            };
            self.indexed.push((sound.recipient, svc));
        }
    }

    pub fn take_for(&mut self, client: ClientId) -> Vec<SvcSound> {
        let mut out = Vec::new();
        self.indexed.retain(|(id, cmd)| {
            if *id == client {
                out.push(*cmd);
                false
            } else {
                true
            }
        });
        out
    }

    pub fn drain_stranded(&mut self) -> Vec<(ClientId, SvcSound)> {
        let leftover = core::mem::take(&mut self.indexed);
        self.stranded = self.stranded.saturating_add(leftover.len() as u64);
        leftover
    }

    pub fn is_empty(&self) -> bool {
        self.indexed.is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SvcLocalSound {
    pub stop: bool,
    pub index: u8,
}

pub fn encode_svc_sounds(out: &mut WireWriter, commands: &[SvcSound]) {
    debug_assert!(commands.len() <= u8::MAX as usize);
    out.put_u8(commands.len() as u8);
    for cmd in commands {
        out.put_u8(cmd.tag());
        out.put_u8(cmd.index);
    }
}

pub fn decode_svc_sounds(input: &mut WireReader<'_>) -> Result<Vec<SvcSound>, WireError> {
    let count = input.get_u8()? as usize;
    let mut commands = Vec::with_capacity(count);
    for _ in 0..count {
        let tag = input.get_u8()?;
        let index = input.get_u8()?;
        commands.push(SvcSound::from_tag(tag, index)?);
    }
    Ok(commands)
}
