use crate::contracts::{NativeDevice, NativeQueue};
use wgpu::BufferUsages;

use crate::resources::BufferStream;

const ARG_WORDS: usize = 5;

#[derive(Default)]
pub(super) struct ExactIndirectDraws {
    stream: BufferStream,

    words: Vec<u32>,

    live: u32,

    resident_allocation: u64,
    revision: Option<u64>,

    visibility_reset: bool,
}

impl ExactIndirectDraws {
    pub(super) fn publish(
        &mut self,
        draws: &mut [super::PreparedExactDraw],
        revision: u64,
        reset_visibility: bool,
        device: &NativeDevice,
        queue: &NativeQueue,
    ) {
        if self.revision == Some(revision)
            && self.live != 0
            && (!reset_visibility || self.visibility_reset)
        {
            self.visibility_reset = reset_visibility;
            return;
        }
        self.revision = None;
        self.live = 0;
        let needed = draws.len() * ARG_WORDS;

        let mut dirty = if self.words.len() == needed {
            None
        } else {
            self.words.clear();
            self.words.resize(needed, 0);
            (needed > 0).then_some((0usize, needed))
        };
        for (slot, draw) in draws.iter_mut().enumerate() {
            let args = match draw.first_instance() {
                Some(constant_base) => {
                    draw.indirect_arg = Some(slot as u32);
                    [draw.count, 1, draw.start, 0, constant_base]
                }
                None => {
                    draw.indirect_arg = None;
                    [0; ARG_WORDS]
                }
            };
            let at = slot * ARG_WORDS;
            if self.words[at..at + ARG_WORDS] != args {
                self.words[at..at + ARG_WORDS].copy_from_slice(&args);
                dirty = Some(match dirty {
                    Some((first, end)) => (first.min(at), end.max(at + ARG_WORDS)),
                    None => (at, at + ARG_WORDS),
                });
            }
        }
        if self.words.is_empty() {
            return;
        }
        self.stream.reserve(
            device.wgpu_device(),
            "iw4_exact_colour_indirect_args",
            BufferUsages::INDIRECT | BufferUsages::STORAGE,
            self.words.len(),
            std::mem::size_of::<u32>(),
        );
        self.stream.set_len(self.words.len());

        if reset_visibility {
            dirty = Some((0, self.words.len()));
        }
        if self.resident_allocation != self.stream.allocation() {
            self.resident_allocation = self.stream.allocation();
            dirty = Some((0, self.words.len()));
        }
        if let Some((first, end)) = dirty {
            let word = std::mem::size_of::<u32>();
            let Some((start_byte, end_byte)) = super::residency::aligned_stream_span(
                first * word,
                end * word,
                self.words.len() * word,
            ) else {
                return;
            };
            let bytes: &[u8] = bytemuck::cast_slice(self.words.as_slice());
            if !self
                .stream
                .write_at(queue, start_byte as u64, &bytes[start_byte..end_byte])
            {
                self.resident_allocation = self.resident_allocation.wrapping_sub(1);
                for draw in draws.iter_mut() {
                    draw.indirect_arg = None;
                }
                return;
            }
        }
        self.live = (self.words.len() / ARG_WORDS) as u32;
        self.revision = Some(revision);
        self.visibility_reset = reset_visibility;
    }

    pub(super) fn buffer(&self) -> Option<&wgpu::Buffer> {
        if self.live == 0 {
            return None;
        }
        self.stream.buffer()
    }

    pub(super) fn byte_offset(slot: u32) -> u64 {
        u64::from(slot) * (ARG_WORDS * std::mem::size_of::<u32>()) as u64
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct IndirectBatch {
    first: u32,
    count: u32,
}

impl IndirectBatch {
    pub(super) fn push(&mut self, slot: u32) -> Option<IndirectBatch> {
        if self.count > 0 && self.first.saturating_add(self.count) == slot {
            self.count = self.count.saturating_add(1);
            return None;
        }
        let flushed = self.take();
        self.first = slot;
        self.count = 1;
        flushed
    }

    pub(super) fn take(&mut self) -> Option<IndirectBatch> {
        let done = *self;
        self.count = 0;
        (done.count > 0).then_some(done)
    }

    pub(super) fn first(&self) -> u32 {
        self.first
    }

    pub(super) fn count(&self) -> u32 {
        self.count
    }
}
