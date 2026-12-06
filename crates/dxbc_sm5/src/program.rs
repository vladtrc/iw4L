use alloc::vec::Vec;
use core::fmt;

const CUSTOMDATA: u16 = 0x35;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramKind {
    Pixel,
    Vertex,
    Geometry,
    Hull,
    Domain,
    Compute,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgramError {
    UnalignedBytes(usize),
    Truncated { at_word: usize },
    UnknownKind(u32),
    ZeroLengthInstruction { at_word: usize },
}

impl fmt::Display for ProgramError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnalignedBytes(len) => write!(f, "program length {len} is not DWORD-aligned"),
            Self::Truncated { at_word } => write!(f, "program is truncated at word {at_word}"),
            Self::UnknownKind(kind) => write!(f, "unknown program type {kind}"),
            Self::ZeroLengthInstruction { at_word } => {
                write!(f, "instruction at word {at_word} has length 0")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction<'a> {
    pub opcode: u16,
    pub tokens: &'a [u32],
}

impl Instruction<'_> {
    pub fn name(&self) -> OpcodeName {
        OpcodeName(self.opcode)
    }

    pub fn extended(&self) -> bool {
        self.tokens[0] & 0x8000_0000 != 0
    }

    pub fn controls(&self) -> u32 {
        (self.tokens[0] >> 11) & 0x1fff
    }
}

#[derive(Clone, Debug)]
pub struct Program {
    pub kind: ProgramKind,
    pub major: u8,
    pub minor: u8,
    pub words: Vec<u32>,
}

impl Program {
    pub fn parse(chunk: &[u8]) -> Result<Self, ProgramError> {
        if !chunk.len().is_multiple_of(4) {
            return Err(ProgramError::UnalignedBytes(chunk.len()));
        }
        let words: Vec<u32> = chunk
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| u32::from_le_bytes(*b))
            .collect();
        let version = *words
            .first()
            .ok_or(ProgramError::Truncated { at_word: 0 })?;
        let length = *words.get(1).ok_or(ProgramError::Truncated { at_word: 1 })? as usize;
        let kind = match version >> 16 {
            0 => ProgramKind::Pixel,
            1 => ProgramKind::Vertex,
            2 => ProgramKind::Geometry,
            3 => ProgramKind::Hull,
            4 => ProgramKind::Domain,
            5 => ProgramKind::Compute,
            other => return Err(ProgramError::UnknownKind(other)),
        };
        if length > words.len() {
            return Err(ProgramError::Truncated { at_word: length });
        }
        Ok(Self {
            kind,
            major: ((version >> 4) & 0xf) as u8,
            minor: (version & 0xf) as u8,
            words: words[..length].to_vec(),
        })
    }

    pub fn instructions(&self) -> Result<Vec<Instruction<'_>>, ProgramError> {
        let mut out = Vec::new();
        let mut at = 2;
        while at < self.words.len() {
            let token = self.words[at];
            let opcode = (token & 0x7ff) as u16;
            let length = if opcode == CUSTOMDATA {
                *self
                    .words
                    .get(at + 1)
                    .ok_or(ProgramError::Truncated { at_word: at + 1 })? as usize
            } else {
                ((token >> 24) & 0x7f) as usize
            };
            if length == 0 {
                return Err(ProgramError::ZeroLengthInstruction { at_word: at });
            }
            let tokens = self
                .words
                .get(at..at + length)
                .ok_or(ProgramError::Truncated { at_word: at })?;
            out.push(Instruction { opcode, tokens });
            at += length;
        }
        Ok(out)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OpcodeName(pub u16);


impl core::fmt::Display for OpcodeName {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "op_{:#x}", self.0)
    }
}
