use super::{
    AssetLinkSink, NestedShaderKind, always_alloc, asset_ptr_at, begin_temp_body, follow_name,
};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    AlignWasteSite, GfxImageGeometry, MaterialGeometry, Ptr, Result, TechniqueArgumentGeometry,
    TechniquePassGeometry, TechniqueSetGeometry, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream,
};

fn load_nested_vertex_decl(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
) -> Result<()> {
    match s.ptr_at(slot, 0)? {
        ZonePtr::Null => Ok(()),
        ZonePtr::Offset(target) => links.nested_vertex_decl_alias(slot, s.resolve_alias(target)),
        ZonePtr::Following | ZonePtr::Insert => {
            if s.begin_body(slot)? {
                load_vertex_decl(s)?;
                links.nested_vertex_decl(s, slot)?;
            }
            Ok(())
        }
    }
}

fn load_nested_shader(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    kind: NestedShaderKind,
    slot: Ptr,
) -> Result<()> {
    match s.ptr_at(slot, 0)? {
        ZonePtr::Null => Ok(()),
        ZonePtr::Offset(target) => links.nested_shader_alias(kind, slot, s.resolve_alias(target)),
        ZonePtr::Following | ZonePtr::Insert => {
            if s.begin_body(slot)? {
                load_shader(s)?;
                links.nested_shader(s, kind, slot)?;
            }
            Ok(())
        }
    }
}

fastfile_iw4::impl_fastfile_material_loaders!(t5);
