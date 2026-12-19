mod convolution;
mod fft;
mod presets;

use convolution::{DelayedStage, Kernel, Stage};
use fft::Fft;
use presets::PRESETS;
use std::sync::OnceLock;

const RATE: usize = 48_000;
const QUANTUM: usize = 128;
const FADE_FRAMES: usize = RATE * 128 / 1000;
type Block = [[f32; 2]; QUANTUM];

struct RoomKernel {
    head: Kernel,
    middle: Kernel,
    tail: Kernel,
}

struct RoomBank {
    rooms: [OnceLock<RoomKernel>; PRESETS.len()],
    max_head_parts: usize,
    max_middle_parts: usize,
    max_tail_parts: usize,
    head_fft: Fft<256>,
    middle_fft: Fft<2048>,
    tail_fft: Fft<8192>,
}

impl RoomBank {
    fn new() -> Self {
        let mut max_head_parts = 1;
        let mut max_middle_parts = 1;
        let mut max_tail_parts = 1;
        for preset in &PRESETS {
            let len = preset.impulse_len();
            max_head_parts = max_head_parts.max(len.min(1024).div_ceil(128));
            max_middle_parts =
                max_middle_parts.max(len.min(8192).saturating_sub(1024).div_ceil(1024));
            max_tail_parts = max_tail_parts.max(len.saturating_sub(8192).div_ceil(4096));
        }
        let bank = Self {
            rooms: std::array::from_fn(|_| OnceLock::new()),
            max_head_parts,
            max_middle_parts,
            max_tail_parts,
            head_fft: Fft::default(),
            middle_fft: Fft::default(),
            tail_fft: Fft::default(),
        };
        bank.ensure_room(0);
        bank
    }

    fn ensure_room(&self, index: usize) -> &RoomKernel {
        let index = if index < PRESETS.len() { index } else { 0 };
        self.rooms[index].get_or_init(|| {
            let preset = &PRESETS[index];
            let impulse = std::array::from_fn(|channel| preset.impulse(index, channel));
            RoomKernel {
                head: Kernel::new::<128, 256>(&impulse, 0, 1024, &self.head_fft),
                middle: Kernel::new::<1024, 2048>(&impulse, 1024, 8192, &self.middle_fft),
                tail: Kernel::new::<4096, 8192>(&impulse, 8192, impulse[0].len(), &self.tail_fft),
            }
        })
    }

    fn ready_room(&self, index: usize) -> &RoomKernel {
        self.rooms
            .get(index)
            .and_then(OnceLock::get)
            .unwrap_or_else(|| self.rooms[0].get().expect("default room kernel prepared"))
    }
}

fn shared_bank() -> &'static RoomBank {
    static BANK: OnceLock<RoomBank> = OnceLock::new();
    BANK.get_or_init(RoomBank::new)
}

struct RoomRender {
    head: Stage<128, 256>,
    middle: DelayedStage<1024, 2048>,
    tail: DelayedStage<4096, 8192>,
}

impl RoomRender {
    fn new(bank: &RoomBank) -> Self {
        Self {
            head: Stage::new(bank.max_head_parts),
            middle: DelayedStage::new(bank.max_middle_parts, 1024),
            tail: DelayedStage::new(bank.max_tail_parts, 8192),
        }
    }

    fn clear(&mut self) {
        self.head.clear();
        self.middle.clear();
        self.tail.clear();
    }

    fn process(&mut self, input: &Block, index: usize, bank: &RoomBank) -> Block {
        let room = bank.ready_room(index);
        let mut output = self.head.process(input, &room.head, &bank.head_fft);
        let middle = self.middle.process(input, &room.middle, &bank.middle_fft);
        let tail = self.tail.process(input, &room.tail, &bank.tail_fft);
        for i in 0..QUANTUM {
            for side in 0..2 {
                output[i][side] += middle[i][side] + tail[i][side];
            }
        }
        output
    }
}

pub(crate) struct RoomProcessor {
    bank: &'static RoomBank,
    renders: [RoomRender; 2],
    rooms: [usize; 2],
    active: usize,
    pending: usize,
    fade: Option<usize>,
    started: bool,
}

impl Default for RoomProcessor {
    fn default() -> Self {
        // Default preset is prepared upfront; additional presets prepare on the control thread
        // before RoomControl publishes them, so the audio callback only borrows ready kernels.
        let bank = shared_bank();
        Self {
            bank,
            renders: std::array::from_fn(|_| RoomRender::new(bank)),
            rooms: [0; 2],
            active: 0,
            pending: 0,
            fade: None,
            started: false,
        }
    }
}

impl RoomProcessor {
    pub(crate) fn prepare_room(index: u8) {
        let _ = shared_bank().ensure_room(usize::from(index));
    }
    pub(crate) fn clear(&mut self) {
        for render in &mut self.renders {
            render.clear();
        }
        self.rooms = [0; 2];
        self.active = 0;
        self.pending = 0;
        self.fade = None;
        self.started = false;
    }

    pub(crate) fn room_index(name: &str) -> Option<u8> {
        PRESETS
            .iter()
            .position(|preset| preset.name.eq_ignore_ascii_case(name))
            .map(|index| index as u8)
    }

    pub(crate) fn set_room(&mut self, index: u8) {
        self.pending = if usize::from(index) < PRESETS.len() {
            usize::from(index)
        } else {
            0
        };
        if !self.started {
            self.rooms[self.active] = self.pending;
        }
    }

    pub(crate) fn process_block(&mut self, input: &Block) -> Block {
        self.started = true;
        if self.fade.is_none() && self.rooms[self.active] != self.pending {
            let next = 1 - self.active;
            self.renders[next].clear();
            self.rooms[next] = self.pending;
            self.fade = Some(0);
        }
        let mut output =
            self.renders[self.active].process(input, self.rooms[self.active], self.bank);
        if let Some(frame) = self.fade {
            let next = 1 - self.active;
            let incoming = self.renders[next].process(input, self.rooms[next], self.bank);
            for i in 0..QUANTUM {
                let fraction = ((frame + i) as f32 / FADE_FRAMES as f32).min(1.0);
                for side in 0..2 {
                    output[i][side] += (incoming[i][side] - output[i][side]) * fraction;
                }
            }
            if frame + QUANTUM >= FADE_FRAMES {
                self.active = next;
                self.fade = None;
            } else {
                self.fade = Some(frame + QUANTUM);
            }
        }
        output
    }
}
