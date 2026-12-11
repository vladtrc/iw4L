use super::{AssetLinkSink, always_alloc, asset_ptr_at};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream};

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct DestructibleDefFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::DESTRUCTIBLE_DEF);
        piece_count: usize = s.i32_at(p, 12)?.max(0) as usize;
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::XModel, p.at(4))?)] _model: ();
            #[custom(asset_ptr_at(s, links, AssetType::XModel, p.at(8))?)] _destroyed_model: ();
            #[custom(load_pieces(s, links, p.at(16), piece_count)?)] _pieces: ();
            #[custom(links.capture_destructible(s, p)?)] _capture: ();
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct PieceFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[custom(load_stages(s, links, p)?)] _stages: ();
            #[custom(asset_ptr_at(s, links, AssetType::PhysConstraints, p.at(sz::DESTRUCTIBLE_PIECE_PHYS_OFF))?)] _constraints: ();
            #[string(sz::DESTRUCTIBLE_PIECE_DAMAGE_SOUND_OFF)] _damage_sound: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Fx, p.at(sz::DESTRUCTIBLE_PIECE_BURN_FX_OFF))?)] _burn_fx: ();
            #[string(sz::DESTRUCTIBLE_PIECE_BURN_SOUND_OFF)] _burn_sound: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct StageFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[custom(asset_ptr_at(s, links, AssetType::Fx, p.at(16))?)] _effect: ();
            #[string(20)] _name: Option<Ptr>;
            #[string(24)] _secondary_name: Option<Ptr>;
            #[string(28)] _tertiary_name: Option<Ptr>;
            #[custom(load_stage_models(s, links, p)?)] _models: ();
            #[custom(asset_ptr_at(s, links, AssetType::PhysPreset, p.at(44))?)] _phys_preset: ();
        }
    }
}

pub(super) fn load_destructible_def(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    DestructibleDefFields::read(s, links).map(|_| ())
}

fn load_pieces(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
    count: usize,
) -> Result<()> {
    if always_alloc(s, slot)? {
        let pieces = s.alloc_load(4, sz::DESTRUCTIBLE_PIECE * count)?;
        s.fixup_slot(slot, pieces)?;
        for i in 0..count {
            PieceFields::read(s, pieces.at(i * sz::DESTRUCTIBLE_PIECE), links)?;
        }
    }
    Ok(())
}

fn load_stages(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    for i in 0..5 {
        StageFields::read(s, p.at(i * sz::DESTRUCTIBLE_STAGE), links)?;
    }
    Ok(())
}

fn load_stage_models(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    for i in 0..3 {
        asset_ptr_at(s, links, AssetType::XModel, p.at(32 + i * 4))?;
    }
    Ok(())
}
