use anim_iw4::{
    FrameKind, Quat, Vec3, full_quat, half_quat, lerp_quat, lerp_vec3, quantized_trans, span,
    time_to_frame,
};

mod delta;
pub use delta::{RootMotionDelta, RootMotionPose};

const ANIM_LOOP: u8 = 0x1;
const ANIM_DELTA: u8 = 0x2;

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RawXAnimParts {
    pub name: String,
    pub data_byte: Vec<u8>,
    pub data_short: Vec<u16>,
    pub data_int: Vec<u32>,
    pub random_data_byte: Vec<u8>,
    pub random_data_short: Vec<u16>,
    pub random_data_int: Vec<u32>,
    pub numframes: u16,
    pub flags: u8,

    pub bone_count: [u8; 10],
    pub framerate: f32,
    pub names: Vec<String>,
    pub notifies: Vec<ClipNotify>,
    pub indices: Vec<u16>,

    pub delta_trans: Option<RawDeltaTrans>,
    pub delta_quat2: Option<RawDeltaQuat>,
    pub delta_quat: Option<RawDeltaQuat>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RawDeltaTrans {
    pub size: u16,
    pub small: bool,

    pub mins: [f32; 3],
    pub step: [f32; 3],
    pub indices: Vec<u16>,

    pub packed: Vec<u8>,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct RawDeltaQuat {
    pub size: u16,
    pub indices: Vec<u16>,
    /// Planar records are expanded to [0,0,z,w]; full records keep all four shorts.
    pub values: Vec<[i16; 4]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipError {
    InvalidDeltaData {
        name: String,
        channel: &'static str,
    },
    Exhausted {
        pool: &'static str,
        needed: usize,
        remaining: usize,
    },
    Trailing {
        name: String,
        pool: &'static str,
        remaining: usize,
    },
    InvalidBoneCounts {
        name: String,
        names: usize,
        quats: usize,
        trans: usize,
    },
    InvalidBoneIndex {
        name: String,
        bone: usize,
        tracks: usize,
    },
    DuplicateTranslation {
        name: String,
        bone: usize,
    },
    MissingTranslation {
        name: String,
        bone: usize,
    },
    NonMonotonicIndices {
        name: String,
    },
}

pub type Result<T> = core::result::Result<T, ClipError>;

#[derive(Debug, Clone)]
pub struct Keyed<T> {
    pub values: Box<[T]>,
    pub frames: FrameIndices,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameIndices {
    Dense,
    Sparse(Box<[u16]>),
}

#[derive(Debug, Clone)]
pub enum Rotation {
    Default,
    HalfKeyed(Keyed<[i16; 2]>),
    FullKeyed(Keyed<[i16; 4]>),
    DeltaKeyed(Keyed<[i16; 4]>),
    HalfConstant(Quat),
    FullConstant(Quat),
}

#[derive(Debug, Clone)]
pub enum Translation {
    Default,
    SmallKeyed {
        mins: [f32; 3],
        step: [f32; 3],
        keys: Keyed<[u8; 3]>,
    },
    FullKeyed {
        mins: [f32; 3],
        step: [f32; 3],
        keys: Keyed<[u16; 3]>,
    },
    Constant(Vec3),
}

#[derive(Debug, Clone)]
pub struct Track {
    pub name: String,
    pub rotation: Rotation,
    pub translation: Translation,
}

#[derive(Debug, Clone)]
pub struct AnimClip {
    pub name: String,
    pub framerate: f32,
    pub numframes: u16,
    pub looping: bool,
    pub tracks: Vec<Track>,
    pub notifies: Vec<ClipNotify>,

    pub delta_enabled: bool,
    pub delta_3d_enabled: bool,
    pub delta_translation: Translation,
    pub delta_rotation: Rotation,
    pub delta_rotation_3d: Rotation,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ClipNotify {
    pub name: String,
    pub time: f32,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SampledTrack {
    pub rotation: Option<Quat>,
    pub translation: Option<Vec3>,
}

impl AnimClip {
    pub fn from_parts(parts: &RawXAnimParts) -> Result<Self> {
        let quats: usize = parts.bone_count[..5].iter().map(|&n| n as usize).sum();
        let trans: usize = parts.bone_count[5..9].iter().map(|&n| n as usize).sum();
        if parts.names.len() != quats || parts.names.len() != trans {
            return Err(ClipError::InvalidBoneCounts {
                name: parts.name.clone(),
                names: parts.names.len(),
                quats,
                trans,
            });
        }

        let mut tracks = parts
            .names
            .iter()
            .cloned()
            .map(|name| Track {
                name,
                rotation: Rotation::Default,
                translation: Translation::Default,
            })
            .collect::<Vec<_>>();
        let mut cursor = Cursor::new(parts);
        let byte_indices = parts.numframes < 256;
        let mut bone = 0;

        for _ in 0..parts.bone_count[0] {
            tracks[bone].rotation = Rotation::Default;
            bone += 1;
        }
        for _ in 0..parts.bone_count[1] {
            let size = cursor.data_u16()?;
            let indices = cursor.indices(size, byte_indices)?;
            let values = (0..=size)
                .map(|_| Ok([cursor.random_short()?, cursor.random_short()?]))
                .collect::<Result<Vec<_>>>()?;
            tracks[bone].rotation = Rotation::HalfKeyed(Keyed::new(values, indices, &parts.name)?);
            bone += 1;
        }
        for _ in 0..parts.bone_count[2] {
            let size = cursor.data_u16()?;
            let indices = cursor.indices(size, byte_indices)?;
            let values = (0..=size)
                .map(|_| {
                    Ok([
                        cursor.random_short()?,
                        cursor.random_short()?,
                        cursor.random_short()?,
                        cursor.random_short()?,
                    ])
                })
                .collect::<Result<Vec<_>>>()?;
            tracks[bone].rotation = Rotation::FullKeyed(Keyed::new(values, indices, &parts.name)?);
            bone += 1;
        }
        for _ in 0..parts.bone_count[3] {
            tracks[bone].rotation =
                Rotation::HalfConstant(half_quat([cursor.data_short()?, cursor.data_short()?]));
            bone += 1;
        }
        for _ in 0..parts.bone_count[4] {
            tracks[bone].rotation = Rotation::FullConstant(full_quat([
                cursor.data_short()?,
                cursor.data_short()?,
                cursor.data_short()?,
                cursor.data_short()?,
            ]));
            bone += 1;
        }

        let mut assigned = vec![false; tracks.len()];
        for _ in 0..parts.bone_count[5] {
            let bone = cursor.bone_index(tracks.len(), &parts.name)?;
            assign_translation(&mut assigned, bone, &parts.name)?;
            let size = cursor.data_u16()?;
            let mins = cursor.float3()?;
            let step = cursor.float3()?;
            let indices = cursor.indices(size, byte_indices)?;
            let values = (0..=size)
                .map(|_| {
                    Ok([
                        cursor.random_byte()?,
                        cursor.random_byte()?,
                        cursor.random_byte()?,
                    ])
                })
                .collect::<Result<Vec<_>>>()?;
            tracks[bone].translation = Translation::SmallKeyed {
                mins,
                step,
                keys: Keyed::new(values, indices, &parts.name)?,
            };
        }
        for _ in 0..parts.bone_count[6] {
            let bone = cursor.bone_index(tracks.len(), &parts.name)?;
            assign_translation(&mut assigned, bone, &parts.name)?;
            let size = cursor.data_u16()?;
            let mins = cursor.float3()?;
            let step = cursor.float3()?;
            let indices = cursor.indices(size, byte_indices)?;
            let values = (0..=size)
                .map(|_| {
                    Ok([
                        cursor.random_short()? as u16,
                        cursor.random_short()? as u16,
                        cursor.random_short()? as u16,
                    ])
                })
                .collect::<Result<Vec<_>>>()?;
            tracks[bone].translation = Translation::FullKeyed {
                mins,
                step,
                keys: Keyed::new(values, indices, &parts.name)?,
            };
        }
        for _ in 0..parts.bone_count[7] {
            let bone = cursor.bone_index(tracks.len(), &parts.name)?;
            assign_translation(&mut assigned, bone, &parts.name)?;
            tracks[bone].translation = Translation::Constant(cursor.float3()?);
        }
        for _ in 0..parts.bone_count[8] {
            let bone = cursor.bone_index(tracks.len(), &parts.name)?;
            assign_translation(&mut assigned, bone, &parts.name)?;
            tracks[bone].translation = Translation::Default;
        }

        for (bone, assigned) in assigned.into_iter().enumerate() {
            if !assigned {
                return Err(ClipError::MissingTranslation {
                    name: parts.name.clone(),
                    bone,
                });
            }
        }
        cursor.finish()?;

        let delta_translation = decode_delta_trans(parts)?;
        let delta_rotation = decode_delta_quat(parts, parts.delta_quat2.as_ref(), true)?;
        let delta_rotation_3d = decode_delta_quat(parts, parts.delta_quat.as_ref(), false)?;

        Ok(Self {
            name: parts.name.clone(),
            framerate: parts.framerate,
            numframes: parts.numframes,
            looping: parts.flags & ANIM_LOOP != 0,
            tracks,
            notifies: parts.notifies.clone(),
            delta_enabled: parts.flags & ANIM_DELTA != 0,
            delta_3d_enabled: parts.flags & 4 != 0,
            delta_translation,
            delta_rotation,
            delta_rotation_3d,
        })
    }

    pub fn duration(&self) -> f32 {
        if self.framerate > 0.0 {
            self.numframes as f32 / self.framerate
        } else {
            0.0
        }
    }

    pub fn frequency(&self) -> f32 {
        let duration = self.duration();
        if duration > 0.0 { 1.0 / duration } else { 0.0 }
    }

    pub fn time_to_frame(&self, time: f32) -> f32 {
        time_to_frame(time, self.framerate, self.numframes, self.looping)
    }

    pub fn sample_track(&self, track: usize, time: f32) -> Option<SampledTrack> {
        let track = self.tracks.get(track)?;
        let frame = self.time_to_frame(time);
        Some(SampledTrack {
            rotation: track.rotation.sample(frame),
            translation: track.translation.sample(frame),
        })
    }

    #[must_use]
    pub fn abs_delta_trans(&self, frac: f32) -> [f32; 3] {
        if frac == 1.0 || self.numframes == 0 {
            return match &self.delta_translation {
                Translation::Default => [0.0; 3],
                Translation::Constant(value) => *value,
                Translation::SmallKeyed { mins, step, keys } => keys
                    .values
                    .last()
                    .copied()
                    .map_or([0.0; 3], |v| quantized_trans(*mins, *step, v)),
                Translation::FullKeyed { mins, step, keys } => keys
                    .values
                    .last()
                    .copied()
                    .map_or([0.0; 3], |v| quantized_trans(*mins, *step, v)),
            };
        }
        let Some(v) = self
            .delta_translation
            .sample(frac.clamp(0.0, 1.0) * f32::from(self.numframes))
        else {
            return [0.0; 3];
        };
        v
    }

    pub fn move_speed(&self) -> f32 {
        if !self.delta_enabled {
            return 0.0;
        }
        let duration = self.duration();
        if duration == 0.0 {
            return 0.0;
        }
        let start = self.abs_delta_trans(0.0);
        let end = self.abs_delta_trans(1.0);
        anim_iw4::vec3_distance(start, end) / duration
    }

    #[must_use]
    pub fn length_msec(&self) -> i32 {
        (self.duration() * 1000.0) as i32
    }

    #[must_use]
    pub fn has_delta(&self) -> bool {
        self.delta_enabled && !matches!(self.delta_translation, Translation::Default)
    }
}

fn decode_delta_trans(parts: &RawXAnimParts) -> Result<Translation> {
    let Some(delta) = parts.delta_trans.as_ref() else {
        return Ok(Translation::Default);
    };
    if delta.size == 0 {
        return Ok(Translation::Constant(delta.mins));
    }
    let n = delta.size as usize + 1;
    if delta.indices.len() != n {
        return Err(ClipError::InvalidDeltaData {
            name: parts.name.clone(),
            channel: "translation",
        });
    }
    let mins = delta.mins;
    let step = delta.step;
    if delta.small {
        if delta.packed.len() < n * 3 {
            return Err(ClipError::InvalidDeltaData {
                name: parts.name.clone(),
                channel: "translation",
            });
        }
        let values = (0..n)
            .map(|i| {
                let o = i * 3;
                [delta.packed[o], delta.packed[o + 1], delta.packed[o + 2]]
            })
            .collect();
        Ok(Translation::SmallKeyed {
            mins,
            step,
            keys: Keyed::new(values, delta.indices.clone(), &parts.name)?,
        })
    } else {
        if delta.packed.len() < n * 6 {
            return Err(ClipError::InvalidDeltaData {
                name: parts.name.clone(),
                channel: "translation",
            });
        }
        let values = (0..n)
            .map(|i| {
                let o = i * 6;
                [
                    u16::from_le_bytes([delta.packed[o], delta.packed[o + 1]]),
                    u16::from_le_bytes([delta.packed[o + 2], delta.packed[o + 3]]),
                    u16::from_le_bytes([delta.packed[o + 4], delta.packed[o + 5]]),
                ]
            })
            .collect();
        Ok(Translation::FullKeyed {
            mins,
            step,
            keys: Keyed::new(values, delta.indices.clone(), &parts.name)?,
        })
    }
}

fn decode_delta_quat(
    parts: &RawXAnimParts,
    delta: Option<&RawDeltaQuat>,
    planar: bool,
) -> Result<Rotation> {
    let Some(delta) = delta else {
        return Ok(Rotation::Default);
    };
    let count = usize::from(delta.size) + 1;
    if delta.values.len() != count || (delta.size != 0 && delta.indices.len() != count) {
        return Err(ClipError::InvalidDeltaData {
            name: parts.name.clone(),
            channel: if planar { "rotation2" } else { "rotation4" },
        });
    }
    if delta.size == 0 {
        let first = delta.values[0].map(|v| f32::from(v) / 32767.0);
        return Ok(if planar {
            Rotation::HalfConstant(first)
        } else {
            Rotation::FullConstant(first)
        });
    }
    Ok(Rotation::DeltaKeyed(Keyed::new(
        delta.values.clone(),
        delta.indices.clone(),
        &parts.name,
    )?))
}

impl<T> Keyed<T> {
    fn new(values: Vec<T>, frames: Vec<u16>, name: &str) -> Result<Self> {
        if frames.windows(2).any(|pair| pair[1] < pair[0]) {
            return Err(ClipError::NonMonotonicIndices {
                name: name.to_owned(),
            });
        }
        let dense = frames
            .iter()
            .enumerate()
            .all(|(i, &frame)| frame == i as u16);
        Ok(Self {
            values: values.into_boxed_slice(),
            frames: if dense {
                FrameIndices::Dense
            } else {
                FrameIndices::Sparse(frames.into_boxed_slice())
            },
        })
    }

    fn kind_and_frames(&self) -> (FrameKind, &[u16]) {
        match &self.frames {
            FrameIndices::Dense => (FrameKind::Dense, &[]),
            FrameIndices::Sparse(frames) => (FrameKind::Sparse, frames),
        }
    }
}

impl Rotation {
    fn sample(&self, frame: f32) -> Option<Quat> {
        match self {
            Self::Default => None,
            Self::HalfConstant(value) | Self::FullConstant(value) => Some(*value),
            Self::HalfKeyed(keys) => {
                if keys.values.is_empty() {
                    return Some(anim_iw4::QUAT_IDENTITY);
                }
                let (kind, frames) = keys.kind_and_frames();
                let (a, b, t) = span(kind, frames, keys.values.len(), frame);
                Some(lerp_quat(
                    half_quat(keys.values[a]),
                    half_quat(keys.values[b]),
                    t,
                ))
            }
            Self::FullKeyed(keys) => {
                if keys.values.is_empty() {
                    return Some(anim_iw4::QUAT_IDENTITY);
                }
                let (kind, frames) = keys.kind_and_frames();
                let (a, b, t) = span(kind, frames, keys.values.len(), frame);
                Some(lerp_quat(
                    full_quat(keys.values[a]),
                    full_quat(keys.values[b]),
                    t,
                ))
            }
            Self::DeltaKeyed(keys) => {
                if keys.values.is_empty() {
                    return Some(anim_iw4::QUAT_IDENTITY);
                }
                let (kind, frames) = keys.kind_and_frames();
                let (a, b, t) = span(kind, frames, keys.values.len(), frame);
                let qa = keys.values[a].map(|v| f32::from(v) / 32767.0);
                let qb = keys.values[b].map(|v| f32::from(v) / 32767.0);
                Some(lerp_quat(qa, qb, t))
            }
        }
    }
}

impl Translation {
    fn sample(&self, frame: f32) -> Option<Vec3> {
        match self {
            Self::Default => None,
            Self::Constant(value) => Some(*value),
            Self::SmallKeyed { mins, step, keys } => {
                if keys.values.is_empty() {
                    return Some(anim_iw4::VEC3_ZERO);
                }
                let (kind, frames) = keys.kind_and_frames();
                let (a, b, t) = span(kind, frames, keys.values.len(), frame);
                Some(lerp_vec3(
                    quantized_trans(*mins, *step, keys.values[a]),
                    quantized_trans(*mins, *step, keys.values[b]),
                    t,
                ))
            }
            Self::FullKeyed { mins, step, keys } => {
                if keys.values.is_empty() {
                    return Some(anim_iw4::VEC3_ZERO);
                }
                let (kind, frames) = keys.kind_and_frames();
                let (a, b, t) = span(kind, frames, keys.values.len(), frame);
                Some(lerp_vec3(
                    quantized_trans(*mins, *step, keys.values[a]),
                    quantized_trans(*mins, *step, keys.values[b]),
                    t,
                ))
            }
        }
    }
}

fn assign_translation(assigned: &mut [bool], bone: usize, name: &str) -> Result<()> {
    if assigned[bone] {
        return Err(ClipError::DuplicateTranslation {
            name: name.to_owned(),
            bone,
        });
    }
    assigned[bone] = true;
    Ok(())
}

struct Cursor<'a> {
    parts: &'a RawXAnimParts,
    data_byte: usize,
    data_short: usize,
    data_int: usize,
    random_byte: usize,
    random_short: usize,
    indices: usize,
}

impl<'a> Cursor<'a> {
    fn new(parts: &'a RawXAnimParts) -> Self {
        Self {
            parts,
            data_byte: 0,
            data_short: 0,
            data_int: 0,
            random_byte: 0,
            random_short: 0,
            indices: 0,
        }
    }

    fn data_byte(&mut self) -> Result<u8> {
        let value = *self.parts.data_byte.get(self.data_byte).ok_or_else(|| {
            self.exhausted("dataByte", 1, self.parts.data_byte.len(), self.data_byte)
        })?;
        self.data_byte += 1;
        Ok(value)
    }

    fn data_short(&mut self) -> Result<i16> {
        let value = *self.parts.data_short.get(self.data_short).ok_or_else(|| {
            self.exhausted("dataShort", 1, self.parts.data_short.len(), self.data_short)
        })? as i16;
        self.data_short += 1;
        Ok(value)
    }

    fn data_u16(&mut self) -> Result<u16> {
        let value = *self.parts.data_short.get(self.data_short).ok_or_else(|| {
            self.exhausted("dataShort", 1, self.parts.data_short.len(), self.data_short)
        })?;
        self.data_short += 1;
        Ok(value)
    }

    fn random_byte(&mut self) -> Result<u8> {
        let value = *self
            .parts
            .random_data_byte
            .get(self.random_byte)
            .ok_or_else(|| {
                self.exhausted(
                    "randomDataByte",
                    1,
                    self.parts.random_data_byte.len(),
                    self.random_byte,
                )
            })?;
        self.random_byte += 1;
        Ok(value)
    }

    fn random_short(&mut self) -> Result<i16> {
        let value = *self
            .parts
            .random_data_short
            .get(self.random_short)
            .ok_or_else(|| {
                self.exhausted(
                    "randomDataShort",
                    1,
                    self.parts.random_data_short.len(),
                    self.random_short,
                )
            })? as i16;
        self.random_short += 1;
        Ok(value)
    }

    fn float3(&mut self) -> Result<Vec3> {
        Ok([self.float()?, self.float()?, self.float()?])
    }

    fn float(&mut self) -> Result<f32> {
        let value = *self.parts.data_int.get(self.data_int).ok_or_else(|| {
            self.exhausted("dataInt", 1, self.parts.data_int.len(), self.data_int)
        })?;
        self.data_int += 1;
        Ok(f32::from_bits(value))
    }

    fn bone_index(&mut self, tracks: usize, name: &str) -> Result<usize> {
        let bone = self.data_byte()? as usize;
        if bone >= tracks {
            return Err(ClipError::InvalidBoneIndex {
                name: name.to_owned(),
                bone,
                tracks,
            });
        }
        Ok(bone)
    }

    fn indices(&mut self, stored_size: u16, byte_indices: bool) -> Result<Vec<u16>> {
        let count = stored_size as usize + 1;
        if byte_indices {
            return (0..count)
                .map(|_| self.data_byte().map(u16::from))
                .collect();
        }
        if stored_size >= 64 {
            let end = self.indices + count;
            let values = self
                .parts
                .indices
                .get(self.indices..end)
                .ok_or_else(|| {
                    self.exhausted("indices", count, self.parts.indices.len(), self.indices)
                })?
                .to_vec();
            self.indices = end;
            let checkpoints = (count - 2) / 256 + 2;
            self.skip_short(checkpoints)?;
            Ok(values)
        } else {
            (0..count)
                .map(|_| self.data_short().map(|value| value as u16))
                .collect()
        }
    }

    fn skip_short(&mut self, count: usize) -> Result<()> {
        let end = self.data_short + count;
        if end > self.parts.data_short.len() {
            return Err(self.exhausted(
                "dataShort",
                count,
                self.parts.data_short.len(),
                self.data_short,
            ));
        }
        self.data_short = end;
        Ok(())
    }

    fn exhausted(
        &self,
        pool: &'static str,
        needed: usize,
        length: usize,
        cursor: usize,
    ) -> ClipError {
        ClipError::Exhausted {
            pool,
            needed,
            remaining: length.saturating_sub(cursor),
        }
    }

    fn finish(&self) -> Result<()> {
        for (pool, cursor, len) in [
            ("dataByte", self.data_byte, self.parts.data_byte.len()),
            ("dataShort", self.data_short, self.parts.data_short.len()),
            ("dataInt", self.data_int, self.parts.data_int.len()),
            (
                "randomDataByte",
                self.random_byte,
                self.parts.random_data_byte.len(),
            ),
            (
                "randomDataShort",
                self.random_short,
                self.parts.random_data_short.len(),
            ),
            ("indices", self.indices, self.parts.indices.len()),
        ] {
            if cursor != len {
                return Err(ClipError::Trailing {
                    name: self.parts.name.clone(),
                    pool,
                    remaining: len - cursor,
                });
            }
        }
        Ok(())
    }
}
