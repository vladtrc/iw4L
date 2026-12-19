use super::{AssetLinkSink, always_array, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, XFILE_BLOCK_SCRIPT, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_simple_loaders!(iw5);

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct ScriptFileFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        header(s, p, 4, s.layout(sz::SCRIPT_FILE, 40));
        compressed_len: usize = s.i32_at(p, s.layout(4, 8))?.max(0) as usize;
        bytecode_len: usize = s.i32_at(p, s.layout(12, 16))?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
        }
        #[block(XFILE_BLOCK_SCRIPT)]
        {
            #[custom(always_array(s, p.at(s.layout(16, 24)), 1, compressed_len)?)] buffer: Option<Ptr>;
        }
        #[block(XFILE_BLOCK_SCRIPT)]
        {
            #[custom(always_array(s, p.at(s.layout(20, 32)), 1, bytecode_len)?)] code: Option<Ptr>;
        }
    }
}

pub(super) fn load_script_file(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    s.walk_stage = "script_file";
    let fields = ScriptFileFields::read(s)?;
    if let Some(buffer) = fields.buffer
        && fields.compressed_len > 0
    {
        let raw = s.slice_at(buffer, 0, fields.compressed_len).unwrap_or(&[]);
        let name = linked_name(s, fields.parent);
        if !name.is_empty() {
            links.capture_raw_file(name, raw, true)?;
            if let Some(code) = fields.code {
                links.capture_script_file(name, raw, s.slice_at(code, 0, fields.bytecode_len)?)?;
            }
        }
    }
    Ok(())
}
