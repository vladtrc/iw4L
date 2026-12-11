use core::fmt;

const END: u16 = 0xffff;
const COMMENT: u16 = 0xfffe;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShaderStage {
    Pixel,
    Vertex,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShaderVersion {
    pub stage: ShaderStage,
    pub major: u8,
    pub minor: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    Empty,
    UnalignedBytes(usize),
    UnsupportedVersion(u32),
    Truncated {
        at_word: usize,
        needed: usize,
        have: usize,
    },
    MissingEnd,
    TrailingWords(usize),
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("shader has no version token"),
            Self::UnalignedBytes(len) => write!(f, "shader length {len} is not DWORD-aligned"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported shader version {version:#010x}")
            }
            Self::Truncated {
                at_word,
                needed,
                have,
            } => write!(
                f,
                "token at word {at_word} needs {needed} words, only {have} remain"
            ),
            Self::MissingEnd => f.write_str("shader has no END token"),
            Self::TrailingWords(words) => write!(f, "END is followed by {words} words"),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TokenStream<'a> {
    bytes: &'a [u8],
    version: ShaderVersion,
}

impl<'a> TokenStream<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, TokenError> {
        if bytes.is_empty() {
            return Err(TokenError::Empty);
        }
        if !bytes.len().is_multiple_of(4) {
            return Err(TokenError::UnalignedBytes(bytes.len()));
        }
        let version_word = word(bytes, 0).ok_or(TokenError::Empty)?;
        let stage = match version_word >> 16 {
            0xffff => ShaderStage::Pixel,
            0xfffe => ShaderStage::Vertex,
            _ => return Err(TokenError::UnsupportedVersion(version_word)),
        };
        let version = ShaderVersion {
            stage,
            major: ((version_word >> 8) & 0xff) as u8,
            minor: (version_word & 0xff) as u8,
        };
        if version.major != 3 || version.minor != 0 {
            return Err(TokenError::UnsupportedVersion(version_word));
        }

        let words = bytes.len() / 4;
        let mut at = 1;
        loop {
            let token = word(bytes, at).ok_or(TokenError::MissingEnd)?;
            let opcode = token as u16;
            if opcode == END {
                let trailing = words - at - 1;
                return if trailing == 0 {
                    Ok(Self { bytes, version })
                } else {
                    Err(TokenError::TrailingWords(trailing))
                };
            }
            let operand_words = if opcode == COMMENT {
                ((token >> 16) & 0x7fff) as usize
            } else {
                ((token >> 24) & 0x0f) as usize
            };
            let needed = operand_words + 1;
            let have = words - at;
            if have < needed {
                return Err(TokenError::Truncated {
                    at_word: at,
                    needed,
                    have,
                });
            }
            at += needed;
        }
    }

    pub const fn version(self) -> ShaderVersion {
        self.version
    }

    pub fn instructions(self) -> Instructions<'a> {
        Instructions {
            bytes: self.bytes,
            at: 1,
            done: false,
        }
    }
}

fn word(bytes: &[u8], index: usize) -> Option<u32> {
    let at = index.checked_mul(4)?;
    let bytes: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

#[derive(Clone, Copy, Debug)]
pub struct Instructions<'a> {
    bytes: &'a [u8],
    at: usize,
    done: bool,
}

impl<'a> Iterator for Instructions<'a> {
    type Item = Result<Instruction<'a>, TokenError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let token = word(self.bytes, self.at)?;
        let opcode = token as u16;
        if opcode == END {
            self.done = true;
            return Some(Ok(Instruction {
                token,
                operands: &[],
                at_word: self.at,
            }));
        }
        let count = if opcode == COMMENT {
            ((token >> 16) & 0x7fff) as usize
        } else {
            ((token >> 24) & 0x0f) as usize
        };
        let next = match self.at.checked_add(count + 1) {
            Some(next) => next,
            None => {
                return Some(Err(TokenError::Truncated {
                    at_word: self.at,
                    needed: count + 1,
                    have: 0,
                }));
            }
        };
        let operands = match self.bytes.get((self.at + 1) * 4..next * 4) {
            Some(operands) => operands,
            None => {
                return Some(Err(TokenError::Truncated {
                    at_word: self.at,
                    needed: count + 1,
                    have: self.bytes.len() / 4 - self.at,
                }));
            }
        };
        let instruction = Instruction {
            token,
            operands,
            at_word: self.at,
        };
        self.at = next;
        Some(Ok(instruction))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Instruction<'a> {
    token: u32,
    operands: &'a [u8],
    at_word: usize,
}

impl<'a> Instruction<'a> {
    pub const fn at_word(self) -> usize {
        self.at_word
    }

    pub const fn opcode(self) -> Opcode {
        Opcode(self.token as u16)
    }

    pub const fn raw_token(self) -> u32 {
        self.token
    }

    pub const fn predicated(self) -> bool {
        self.token & 0x1000_0000 != 0
    }

    pub const fn coissue(self) -> bool {
        self.token & 0x4000_0000 != 0
    }

    pub const fn operand_len(self) -> usize {
        self.operands.len() / 4
    }

    pub fn operand(self, index: usize) -> Option<u32> {
        word(self.operands, index)
    }

    pub fn is_comment(self) -> bool {
        self.opcode().raw() == COMMENT
    }

    pub fn is_end(self) -> bool {
        self.opcode().raw() == END
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opcode(u16);

impl Opcode {
    pub const fn from_raw(raw: u16) -> Self {
        Self(raw)
    }

    pub const fn raw(self) -> u16 {
        self.0
    }
}
