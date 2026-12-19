pub use fastfile_iw4::envelope::{FileHeaderError, MAGIC_SIGNED, MAGIC_UNSIGNED, Signing};

pub const ZONE_VERSION_PC: u32 = 0x1D9;
pub const FILE_PREAMBLE_LEN: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileHeader {
    pub signing: Signing,
    pub version: u32,
}

pub fn parse_file_header(bytes: &[u8]) -> Result<FileHeader, FileHeaderError> {
    let (signing, version) = fastfile_iw4::envelope::parse_file_header_prefix(
        bytes,
        ZONE_VERSION_PC,
        FILE_PREAMBLE_LEN,
    )?;
    Ok(FileHeader { signing, version })
}
