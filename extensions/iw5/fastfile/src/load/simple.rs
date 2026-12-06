use super::{AssetLinkSink, always_array, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, XFILE_BLOCK_SCRIPT, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_simple_loaders!(iw5);

pub(super) fn load_script_file(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    s.walk_stage = "script_file";
    let p = s.alloc_load(4, s.layout(sz::SCRIPT_FILE, 40))?;
    let compressed_len = s.i32_at(p, s.layout(4, 8))?.max(0) as usize;
    let bytecode_len = s.i32_at(p, s.layout(12, 16))?.max(0) as usize;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    s.push(XFILE_BLOCK_SCRIPT)?;
    let buf_ptr = always_array(s, p.at(s.layout(16, 24)), 1, compressed_len)?;
    s.pop()?;
    s.push(XFILE_BLOCK_SCRIPT)?;
    let code_ptr = always_array(s, p.at(s.layout(20, 32)), 1, bytecode_len)?;
    s.pop()?;
    if let Some(px) = buf_ptr
        && compressed_len > 0
    {
        let raw = s.slice_at(px, 0, compressed_len).unwrap_or(&[]);
        let name = linked_name(s, p);
        if !name.is_empty() {
            links.capture_raw_file(name, raw, true)?;
            if let Some(code) = code_ptr {
                links.capture_script_file(name, raw, s.slice_at(code, 0, bytecode_len)?)?;
            }
        }
    }
    s.pop()
}
