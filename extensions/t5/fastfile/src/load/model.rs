use super::{AssetLinkSink, always_alloc, always_array, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::xmodel_lod as lod;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_model_loaders!(t5);

fn load_collmap(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    if always_alloc(s, p.at(0))? {
        let list = s.alloc_load(4, sz::PHYS_GEOM_LIST)?;
        s.fixup_slot(p.at(0), list)?;
        let count = s.u32_at(list, 0)? as usize;
        if always_alloc(s, list.at(4))? {
            let arr = s.alloc_load(16, sz::PHYS_GEOM_INFO * count)?;
            s.fixup_slot(list.at(4), arr)?;
            for i in 0..count {
                let g = arr.at(i * sz::PHYS_GEOM_INFO);
                if s.begin_body(g.at(0))? {
                    let brush = load_brush_wrapper(s)?;
                    s.fixup_slot(g.at(0), brush)?;
                }
            }
        }
    }
    Ok(())
}

fn load_brush_wrapper(s: &mut ZoneStream<'_>) -> Result<Ptr> {
    let p = s.alloc_load(16, sz::BRUSH_WRAPPER)?;
    let numsides = s.u32_at(p, sz::BRUSH_WRAPPER_NUMSIDES_OFF)? as usize;
    let numverts = s.u32_at(p, sz::BRUSH_WRAPPER_NUMVERTS_OFF)? as usize;

    if always_alloc(s, p.at(sz::BRUSH_WRAPPER_SIDES_OFF))? {
        let sides = s.alloc_load(4, sz::CBRUSH_SIDE * numsides)?;
        s.fixup_slot(p.at(sz::BRUSH_WRAPPER_SIDES_OFF), sides)?;
        for i in 0..numsides {
            let sp = sides.at(i * sz::CBRUSH_SIDE);
            if s.begin_body(sp.at(0))? {
                let plane = s.alloc_load(4, sz::CPLANE)?;
                s.fixup_slot(sp.at(0), plane)?;
            }
        }
    }
    s.plain_array(p, sz::BRUSH_WRAPPER_VERTS_OFF, 4, 12, numverts)?;
    s.plain_array(p, sz::BRUSH_WRAPPER_PLANES_OFF, 4, sz::CPLANE, numsides)?;
    Ok(p)
}

pub(super) fn load_phys_constraints(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    let p = s.alloc_load(4, sz::PHYS_CONSTRAINTS)?;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    let data = p.at(8);
    for i in 0..16 {
        let c = data.at(i * sz::PHYS_CONSTRAINT);
        follow_name(s, c, sz::PHYS_CONSTRAINT_BONE1_OFF)?;
        follow_name(s, c, sz::PHYS_CONSTRAINT_BONE2_OFF)?;
        asset_ptr_at(
            s,
            links,
            AssetType::Material,
            c.at(sz::PHYS_CONSTRAINT_MATERIAL_OFF),
        )?;
    }
    s.pop()
}

pub(super) fn load_xmodel_pieces(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    let p = s.alloc_load(4, sz::XMODEL_PIECES)?;
    let num_pieces = s.i32_at(p, 4)?.max(0) as usize;
    s.push(XFILE_BLOCK_VIRTUAL)?;
    follow_name(s, p, 0)?;
    if let Some(pieces) = always_array(s, p.at(8), 4, sz::XMODEL_PIECE * num_pieces)? {
        for i in 0..num_pieces {
            asset_ptr_at(s, links, AssetType::XModel, pieces.at(i * sz::XMODEL_PIECE))?;
        }
    }
    s.pop()
}
