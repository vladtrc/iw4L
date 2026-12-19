pub use fastfile_iw4::envelope::{
    FILE_PREAMBLE_LEN, FileHeader, FileHeaderError, MAGIC_AUTH_HEADER, MAGIC_SIGNED,
    MAGIC_UNSIGNED, Signing,
};

pub const ZONE_VERSION_PC: u32 = 1;

pub fn parse_file_header(bytes: &[u8]) -> Result<FileHeader, FileHeaderError> {
    fastfile_iw4::envelope::parse_file_header_with_version(bytes, ZONE_VERSION_PC)
}
