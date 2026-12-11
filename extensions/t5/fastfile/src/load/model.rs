use super::{AssetLinkSink, always_alloc, always_array, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::xmodel_lod as lod;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

fastfile_iw4::impl_fastfile_model_loaders!(t5);

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct BrushWrapperFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        embedded(s, p);
        side_count: usize = s.u32_at(p, sz::BRUSH_WRAPPER_NUMSIDES_OFF)? as usize;
        vertex_count: usize = s.u32_at(p, sz::BRUSH_WRAPPER_NUMVERTS_OFF)? as usize;
        {
            #[custom(load_brush_sides(s, p, side_count)?)] _sides: ();
            #[array((sz::BRUSH_WRAPPER_VERTS_OFF, 4, 12, vertex_count))] _vertices: Option<Ptr>;
            #[array((sz::BRUSH_WRAPPER_PLANES_OFF, 4, sz::CPLANE, side_count))] _planes: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct PhysConstraintsFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::PHYS_CONSTRAINTS);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_phys_constraint_rows(s, links, p.at(8))?)] _constraints: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct PhysConstraintFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[string(sz::PHYS_CONSTRAINT_BONE1_OFF)] _bone1: Option<Ptr>;
            #[string(sz::PHYS_CONSTRAINT_BONE2_OFF)] _bone2: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(sz::PHYS_CONSTRAINT_MATERIAL_OFF))?)] _material: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct XModelPiecesFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::XMODEL_PIECES);
        piece_count: usize = s.i32_at(p, 4)?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_xmodel_piece_rows(s, links, p.at(8), piece_count)?)] _pieces: ();
        }
    }
}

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
    BrushWrapperFields::read(s, p)?;
    Ok(p)
}

fn load_brush_sides(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<()> {
    if always_alloc(s, p.at(sz::BRUSH_WRAPPER_SIDES_OFF))? {
        let sides = s.alloc_load(4, sz::CBRUSH_SIDE * count)?;
        s.fixup_slot(p.at(sz::BRUSH_WRAPPER_SIDES_OFF), sides)?;
        for i in 0..count {
            let side = sides.at(i * sz::CBRUSH_SIDE);
            if s.begin_body(side.at(0))? {
                let plane = s.alloc_load(4, sz::CPLANE)?;
                s.fixup_slot(side.at(0), plane)?;
            }
        }
    }
    Ok(())
}

pub(super) fn load_phys_constraints(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    PhysConstraintsFields::read(s, links).map(|_| ())
}

fn load_phys_constraint_rows(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<()> {
    for i in 0..16 {
        PhysConstraintFields::read(s, p.at(i * sz::PHYS_CONSTRAINT), links)?;
    }
    Ok(())
}

pub(super) fn load_xmodel_pieces(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    XModelPiecesFields::read(s, links).map(|_| ())
}

fn load_xmodel_piece_rows(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<()> {
    if let Some(pieces) = always_array(s, slot, 4, sz::XMODEL_PIECE * count)? {
        for i in 0..count {
            asset_ptr_at(s, links, AssetType::XModel, pieces.at(i * sz::XMODEL_PIECE))?;
        }
    }
    Ok(())
}
