use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PcmError {
    UnsupportedChannels,
    UnsupportedBitDepth,
    InvalidRate,
    Empty,
    PartialFrame,
    NonFinite,
    MemoryLimit,
}

impl std::fmt::Display for PcmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::UnsupportedChannels => "unsupported PCM channel count",
            Self::UnsupportedBitDepth => "unsupported PCM bit depth",
            Self::InvalidRate => "invalid PCM sample rate",
            Self::Empty => "PCM contains no samples",
            Self::PartialFrame => "PCM ends with an incomplete sample frame",
            Self::NonFinite => "PCM contains a non-finite sample",
            Self::MemoryLimit => "PCM memory budget exceeded",
        })
    }
}

impl std::error::Error for PcmError {}

#[derive(Clone, Debug)]
pub struct PcmBuffer {
    allocation: Arc<PcmAllocation>,
    len: usize,
    channels: u16,
    rate: u32,
}

pub(crate) const CHUNK_SAMPLES: usize = 1 << 16;

#[derive(Debug)]
enum Samples {
    Chunked(Box<[Box<[i16]>]>),
    Zone {
        bytes: crate::EncodedAudio,
        wide: bool,
    },
    Packed(asset_transport::cooked_bundle::MappedCache),
}

#[derive(Debug)]
struct PcmAllocation {
    samples: Samples,
    _reservation: crate::pcm_budget::PcmReservation,
}

impl PcmBuffer {
    pub(crate) fn validate_geometry(channels: u16, rate: u32) -> Result<(), PcmError> {
        if !(1..=2).contains(&channels) {
            return Err(PcmError::UnsupportedChannels);
        }
        if rate == 0 {
            return Err(PcmError::InvalidRate);
        }
        Ok(())
    }

    pub(crate) fn validate_size(samples: usize, channels: u16, rate: u32) -> Result<(), PcmError> {
        Self::validate_geometry(channels, rate)?;
        if samples == 0 {
            return Err(PcmError::Empty);
        }
        if !samples.is_multiple_of(usize::from(channels)) {
            return Err(PcmError::PartialFrame);
        }
        Ok(())
    }

    fn with_reservation(
        samples: Samples,
        len: usize,
        channels: u16,
        rate: u32,
        reservation: crate::pcm_budget::PcmReservation,
    ) -> Self {
        Self {
            allocation: Arc::new(PcmAllocation {
                samples,
                _reservation: reservation,
            }),
            len,
            channels,
            rate,
        }
    }

    pub(crate) fn from_chunks(
        chunks: Box<[Box<[i16]>]>,
        len: usize,
        channels: u16,
        rate: u32,
        reservation: crate::pcm_budget::PcmReservation,
    ) -> Result<Self, PcmError> {
        Self::validate_size(len, channels, rate)?;
        Ok(Self::with_reservation(
            Samples::Chunked(chunks),
            len,
            channels,
            rate,
            reservation,
        ))
    }

    pub(crate) fn from_zone(
        bytes: crate::EncodedAudio,
        bits: i32,
        channels: u16,
        rate: u32,
    ) -> Result<Self, PcmError> {
        Self::validate_geometry(channels, rate)?;
        let wide = match bits {
            8 => false,
            16 => true,
            _ => return Err(PcmError::UnsupportedBitDepth),
        };
        let sample_bytes = if wide { 2 } else { 1 };
        if !bytes
            .len()
            .is_multiple_of(sample_bytes * usize::from(channels))
        {
            return Err(PcmError::PartialFrame);
        }
        let len = bytes.len() / sample_bytes;
        Self::validate_size(len, channels, rate)?;
        let reservation = crate::pcm_budget::PcmReservation::reserve(0)?;
        Ok(Self::with_reservation(
            Samples::Zone { bytes, wide },
            len,
            channels,
            rate,
            reservation,
        ))
    }

    /// A cooked stream is signed little-endian PCM16, with a fixed header.
    /// Playback borrows the same map pages instead of allocating a clip-sized
    /// heap buffer. Pages are backed by the immutable map pack on disk.
    pub(crate) fn from_packed_pcm(
        map: asset_transport::cooked_bundle::MappedCache,
    ) -> Option<Self> {
        if map.get(..8)? != b"IWLPCM01" {
            return None;
        }
        let rate = u32::from_le_bytes(map.get(8..12)?.try_into().ok()?);
        let channels = u16::from_le_bytes(map.get(12..14)?.try_into().ok()?);
        if map.get(14..16)? != [16, 0] {
            return None;
        }
        let len = usize::try_from(u64::from_le_bytes(map.get(16..24)?.try_into().ok()?)).ok()?;
        if len.checked_mul(2)?.checked_add(24)? != map.len() {
            return None;
        }
        Self::validate_size(len, channels, rate).ok()?;
        let samples = map.view(24..map.len())?;
        let reservation = crate::pcm_budget::PcmReservation::reserve(0).ok()?;
        Some(Self::with_reservation(
            Samples::Packed(samples),
            len,
            channels,
            rate,
            reservation,
        ))
    }

    pub(crate) fn write_packed_pcm(&self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        out.write_all(b"IWLPCM01")?;
        out.write_all(&self.rate.to_le_bytes())?;
        out.write_all(&self.channels.to_le_bytes())?;
        out.write_all(&16u16.to_le_bytes())?;
        out.write_all(&(self.len as u64).to_le_bytes())?;
        match &self.allocation.samples {
            Samples::Packed(bytes) => out.write_all(&bytes[..self.len * 2]),
            Samples::Zone { bytes, wide: true } => out.write_all(&bytes[..self.len * 2]),
            Samples::Chunked(chunks) => {
                let mut bytes = Vec::with_capacity(CHUNK_SAMPLES * 2);
                let mut remaining = self.len;
                for chunk in chunks {
                    let count = remaining.min(chunk.len());
                    bytes.clear();
                    for &sample in &chunk[..count] {
                        bytes.extend_from_slice(&sample.to_le_bytes());
                    }
                    out.write_all(&bytes)?;
                    remaining -= count;
                    if remaining == 0 {
                        break;
                    }
                }
                Ok(())
            }
            Samples::Zone { bytes, wide: false } => {
                let mut packed = Vec::with_capacity(CHUNK_SAMPLES * 2);
                for chunk in bytes[..self.len].chunks(CHUNK_SAMPLES) {
                    packed.clear();
                    for &sample in chunk {
                        packed.extend_from_slice(&((i16::from(sample) - 128) * 256).to_le_bytes());
                    }
                    out.write_all(&packed)?;
                }
                Ok(())
            }
        }
    }

    pub(crate) fn prefix_frames(&self, frames: usize) -> Result<Self, PcmError> {
        let samples = frames
            .checked_mul(usize::from(self.channels))
            .ok_or(PcmError::PartialFrame)?;
        if samples == 0 {
            return Err(PcmError::Empty);
        }
        if samples > self.len {
            return Err(PcmError::PartialFrame);
        }
        Ok(Self {
            len: samples,
            ..self.clone()
        })
    }

    pub fn sample(&self, index: usize) -> f32 {
        match &self.allocation.samples {
            Samples::Chunked(chunks) => {
                f32::from(chunks[index / CHUNK_SAMPLES][index % CHUNK_SAMPLES]) / 32768.0
            }
            Samples::Zone { bytes, wide: true } => {
                f32::from(i16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]])) / 32768.0
            }
            Samples::Zone { bytes, wide: false } => (f32::from(bytes[index]) - 128.0) / 128.0,
            Samples::Packed(bytes) => {
                f32::from(i16::from_le_bytes([bytes[index * 2], bytes[index * 2 + 1]])) / 32768.0
            }
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn resident_bytes(&self) -> usize {
        match &self.allocation.samples {
            Samples::Chunked(chunks) => {
                chunks.iter().map(|chunk| chunk.len()).sum::<usize>() * size_of::<i16>()
            }
            Samples::Zone { .. } | Samples::Packed(_) => 0,
        }
    }
    pub fn shared(&self) -> bool {
        Arc::strong_count(&self.allocation) > 1
    }
    pub fn channels(&self) -> u16 {
        self.channels
    }
    pub fn rate(&self) -> u32 {
        self.rate
    }
}
