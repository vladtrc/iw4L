pub(crate) use asset_audio::{PcmBuffer, PcmError};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct LivePan {
    channels: Arc<AtomicU64>,
}

impl LivePan {
    pub fn unity() -> Self {
        Self::new(1.0, 1.0)
    }

    pub fn new(left: f32, right: f32) -> Self {
        Self {
            channels: Arc::new(AtomicU64::new(
                u64::from(left.to_bits()) | (u64::from(right.to_bits()) << 32),
            )),
        }
    }

    pub fn set(&self, left: f32, right: f32) {
        self.channels.store(
            u64::from(left.to_bits()) | (u64::from(right.to_bits()) << 32),
            Ordering::Relaxed,
        );
    }

    pub fn get(&self) -> (f32, f32) {
        let channels = self.channels.load(Ordering::Relaxed);
        (
            f32::from_bits(channels as u32),
            f32::from_bits((channels >> 32) as u32),
        )
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GainEnvelope {
    from: f32,
    to: f32,
    start: u64,
    end: u64,
}

impl Default for GainEnvelope {
    fn default() -> Self {
        Self {
            from: 1.0,
            to: 1.0,
            start: 0,
            end: 0,
        }
    }
}

impl GainEnvelope {
    pub fn sample(self, frame: u64) -> f32 {
        if frame < self.start {
            return self.from;
        }
        if frame >= self.end || self.end <= self.start {
            return self.to;
        }
        let t = (frame - self.start) as f64 / (self.end - self.start) as f64;
        (f64::from(self.from) + (f64::from(self.to) - f64::from(self.from)) * t) as f32
    }
}

#[derive(Debug)]
struct GainState {
    writer: Mutex<GainEnvelope>,
    sequence: AtomicU64,
    values: AtomicU64,
    start: AtomicU64,
    end: AtomicU64,
}

#[derive(Clone, Debug)]
pub(crate) struct LiveGain(Arc<GainState>);

impl Default for LiveGain {
    fn default() -> Self {
        Self(Arc::new(GainState {
            writer: Mutex::new(GainEnvelope::default()),
            sequence: AtomicU64::new(0),
            values: AtomicU64::new(
                u64::from(1.0f32.to_bits()) | (u64::from(1.0f32.to_bits()) << 32),
            ),
            start: AtomicU64::new(0),
            end: AtomicU64::new(0),
        }))
    }
}

impl LiveGain {
    pub(crate) fn set(&self, gain: f32) {
        self.fade(0, gain, 0);
    }
    pub(crate) fn fade(&self, frame: u64, to: f32, frames: u64) {
        let mut current = self
            .0
            .writer
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let to = if to.is_finite() { to.max(0.0) } else { 0.0 };
        *current = GainEnvelope {
            from: current.sample(frame),
            to,
            start: frame,
            end: frame.saturating_add(frames),
        };
        self.0.sequence.fetch_add(1, Ordering::SeqCst);
        self.0.values.store(
            u64::from(current.from.to_bits()) | (u64::from(current.to.to_bits()) << 32),
            Ordering::SeqCst,
        );
        self.0.start.store(current.start, Ordering::SeqCst);
        self.0.end.store(current.end, Ordering::SeqCst);
        self.0.sequence.fetch_add(1, Ordering::SeqCst);
    }
    fn snapshot(&self, cached: &mut GainEnvelope) {
        // A concurrent writer leaves the render-owned previous snapshot intact;
        // all fields are atomic and SeqCst orders the two sequence observations.
        let before = self.0.sequence.load(Ordering::SeqCst);
        if before & 1 != 0 {
            return;
        }
        let values = self.0.values.load(Ordering::SeqCst);
        let next = GainEnvelope {
            from: f32::from_bits(values as u32),
            to: f32::from_bits((values >> 32) as u32),
            start: self.0.start.load(Ordering::SeqCst),
            end: self.0.end.load(Ordering::SeqCst),
        };
        if before == self.0.sequence.load(Ordering::SeqCst) {
            *cached = next;
        }
    }
}

pub(crate) struct RenderGains {
    pan: [f32; 2],
    envelopes: [GainEnvelope; 3],
}

impl RenderGains {
    pub fn sample(&self, frame: u64) -> [f32; 2] {
        let gain = self
            .envelopes
            .iter()
            .map(|envelope| envelope.sample(frame))
            .product::<f32>();
        [self.pan[0] * gain, self.pan[1] * gain]
    }
}

pub(crate) struct CueRelease {
    gain: LiveGain,
    end: AtomicU64,
}

impl Default for CueRelease {
    fn default() -> Self {
        Self {
            gain: LiveGain::default(),
            end: AtomicU64::new(u64::MAX),
        }
    }
}

impl CueRelease {
    pub fn fade_in(&self, frame: u64, frames: u64) {
        self.gain.set(0.0);
        self.gain.fade(frame, 1.0, frames);
    }
    pub fn fade_to(&self, frame: u64, to: f32, frames: u64) -> bool {
        if self.requested() {
            return false;
        }
        self.gain.fade(frame, to, frames);
        true
    }
    pub fn release(&self, frame: u64, frames: u64) {
        self.gain.fade(frame, 0.0, frames);
        self.end.store(
            frame.saturating_add(frames).min(u64::MAX - 1),
            Ordering::Release,
        );
    }
    pub fn requested(&self) -> bool {
        self.end.load(Ordering::Acquire) != u64::MAX
    }
    pub fn expired(&self, frame: u64) -> bool {
        frame >= self.end.load(Ordering::Acquire)
    }
}

#[derive(Clone)]
pub(crate) struct RenderMedia {
    pub master_slave: Option<crate::master::MasterVoice>,
    pub eq_channel: Option<u8>,
    pub eq_entity: Option<u32>,
    pub room: Option<crate::room_mix::RoomVoice>,
    pcm: PcmBuffer,
    pub pan: Option<LivePan>,
    pub output_gain: [f32; 2],
    pub gain: Option<LiveGain>,
    pub channel_gain: Option<LiveGain>,
    pub rate_scale: Option<Arc<std::sync::atomic::AtomicU32>>,
    pub release: Option<Arc<CueRelease>>,
    pub bus: asset_core::FamilyId,
}

impl RenderMedia {
    pub(crate) fn playback_rate_scale(&self) -> f32 {
        self.rate_scale
            .as_ref()
            .map_or(1.0, |rate| f32::from_bits(rate.load(Ordering::Relaxed)))
    }
    pub(crate) fn from_buffer(pcm: PcmBuffer) -> Self {
        Self {
            pcm,
            master_slave: None,
            room: None,
            eq_channel: None,
            eq_entity: None,
            pan: None,
            output_gain: [1.0; 2],
            gain: None,
            channel_gain: None,
            rate_scale: None,
            release: None,
            bus: asset_core::FamilyId::IW4,
        }
    }

    pub(crate) fn rate(&self) -> u32 {
        self.pcm.rate()
    }
    pub fn frames(&self) -> usize {
        self.pcm.len() / usize::from(self.pcm.channels())
    }

    pub fn gains(&self, cached: &mut [GainEnvelope; 3]) -> RenderGains {
        for (binding, cache) in [
            self.gain.as_ref(),
            self.channel_gain.as_ref(),
            self.release.as_ref().map(|release| &release.gain),
        ]
        .into_iter()
        .zip(cached.iter_mut())
        {
            if let Some(binding) = binding {
                binding.snapshot(cache);
            } else {
                *cache = GainEnvelope::default();
            }
        }
        let (left, right) = self.pan.as_ref().map_or((1.0, 1.0), LivePan::get);
        RenderGains {
            pan: [left, right],
            envelopes: *cached,
        }
    }

    fn frame(&self, index: usize) -> [f32; 2] {
        let start = index * usize::from(self.pcm.channels());
        let left = self.pcm.sample(start);
        let right = if self.pcm.channels() == 1 {
            left
        } else {
            self.pcm.sample(start + 1)
        };
        [left * self.output_gain[0], right * self.output_gain[1]]
    }

    pub fn interpolate(&self, position: f64, looping: bool) -> [f32; 2] {
        let first = position as usize;
        let last = self.frames() - 1;
        let next = if first >= last {
            if looping { 0 } else { last }
        } else {
            first + 1
        };
        let a = self.frame(first.min(last));
        let b = self.frame(next);
        let t = (position - first as f64) as f32;
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    }
}
