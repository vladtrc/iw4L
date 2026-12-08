use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, XFILE_BLOCK_TEMP, ZoneError, ZonePtr, ZoneStream};

mod clipmap;
mod destructible;
mod fx;
mod gfxworld;
mod glass;
mod material;
mod menu;
mod model;
mod simple;
mod sound;
mod weapon;
mod world;
mod xanim;

fn load_asset_body_observed(
    s: &mut ZoneStream<'_>,
    ty: AssetType,
    links: &mut dyn AssetLinkSink,
) -> Result<()> {
    use AssetType::*;
    match ty {
        TechniqueSet => material::load_technique_set(s, links),
        Material => material::load_material(s, links),
        Image => material::load_image(s),
        Fx => fx::load_fx(s, links),
        XModel => model::load_xmodel(s, links),
        PhysConstraints => model::load_phys_constraints(s, links),
        DestructibleDef => destructible::load_destructible_def(s, links),
        ComWorld => world::load_comworld(s),
        LightDef => world::load_light_def(s, links),
        GfxWorld => gfxworld::load_gfxworld(s, links),
        Glasses => glass::load_glasses(s, links),
        GameWorldMp => world::load_game_world_mp(s),
        GameWorldSp => world::load_game_world_sp(s),
        XGlobals => simple::load_xglobals(s),
        EmblemSet => simple::load_emblem_set(s, links),
        ClipMapMp | ClipMapSp => clipmap::load_clip_map(s, links),
        MapEnts => simple::load_map_ents(s),
        XModelPieces => model::load_xmodel_pieces(s, links),
        Sound => sound::load_snd_bank(s, links),
        SoundPatch => sound::load_snd_patch(s, links),
        SndDriverGlobals => sound::load_snd_driver_globals(s, links),
        Localize => simple::load_localize(s, links),
        RawFile => simple::load_raw_file(s, links),
        PhysPreset => simple::load_phys_preset(s),
        XAnimParts => xanim::load_xanim_parts(s, links),
        MenuList => menu::load_menu_list(s, links),
        Font => simple::load_font(s, links),
        Weapon => weapon::load_weapon(s, links),
        ImpactFx => load_impact_fx(s, links),
        StringTable => simple::load_string_table(s, links),
        Ddl => simple::load_ddl(s),
        other => Err(ZoneError::NoAssetLoader(other)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NestedShaderKind {
    Vertex,
    Pixel,
}

pub trait AssetLinkSink {
    fastfile_iw4::fastfile_sink_defaults!();

    fn loaded(
        &mut self,
        s: &ZoneStream<'_>,
        ty: AssetType,
        slot: Ptr,
        insert_slot: Option<Ptr>,
    ) -> Result<()>;

    fn alias(&mut self, ty: AssetType, slot: Ptr, target: Ptr) -> Result<()>;

    fn capture_impact_fx(&mut self, _s: &ZoneStream<'_>, _name: Ptr, _entries: Ptr) -> Result<()> {
        Ok(())
    }

    fn capture_destructible(&mut self, _s: &ZoneStream<'_>, _header: Ptr) -> Result<()> {
        Ok(())
    }

    fn remember_material_name(&mut self, _slot: Ptr, _insert_slot: Option<Ptr>, _name: Ptr) {}

    fn material_name_ptr(&self, _slot: Ptr) -> Option<Ptr> {
        None
    }

    fn capture_xanim(
        &mut self,
        s: &ZoneStream<'_>,
        geometry: crate::zone::XAnimPartsGeometry,
    ) -> Result<()> {
        let _ = (s, geometry);
        Ok(())
    }

    fn capture_snd_curves(&mut self, s: &ZoneStream<'_>, rows: Ptr, count: usize) -> Result<()> {
        let _ = (s, rows, count);
        Ok(())
    }

    fn capture_snd_groups(&mut self, s: &ZoneStream<'_>, rows: Ptr, count: usize) -> Result<()> {
        let _ = (s, rows, count);
        Ok(())
    }

    fn nested_shader(
        &mut self,
        s: &ZoneStream<'_>,
        kind: NestedShaderKind,
        slot: Ptr,
    ) -> Result<()> {
        let _ = (s, kind, slot);
        Ok(())
    }

    fn nested_shader_alias(
        &mut self,
        kind: NestedShaderKind,
        slot: Ptr,
        target: Ptr,
    ) -> Result<()> {
        let _ = (kind, slot, target);
        Ok(())
    }

    fn nested_vertex_decl(&mut self, s: &ZoneStream<'_>, slot: Ptr) -> Result<()> {
        let _ = (s, slot);
        Ok(())
    }

    fn nested_vertex_decl_alias(&mut self, slot: Ptr, target: Ptr) -> Result<()> {
        let _ = (slot, target);
        Ok(())
    }

    fn capture_fx(
        &mut self,
        s: &ZoneStream<'_>,
        geometry: crate::zone::FxEffectDefGeometry,
    ) -> Result<()> {
        let _ = (s, geometry);
        Ok(())
    }
}

fastfile_iw4::impl_fastfile_load_helpers!();

pub fn load_asset_at_observed(
    s: &mut ZoneStream<'_>,
    ty: AssetType,
    slot: Ptr,
    links: &mut dyn AssetLinkSink,
) -> Result<bool> {
    fastfile_iw4::walk_fastfile_asset!(
        s,
        ty,
        slot,
        links,
        target,
        insert_slot,
        Ok(false),
        Ok(true),
        {},
        {
            if ty == AssetType::Material
                && let Some(name) = s.latest_material().and_then(|g| g.name)
            {
                links.remember_material_name(slot, insert_slot, name);
            }
            if ty == AssetType::XModel
                && let Some(name) = s.latest_xmodel().and_then(|g| g.name)
            {
                links.remember_xmodel_name(slot, insert_slot, name);
            }
        }
    )
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct ImpactFxFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::FX_IMPACT_TABLE);
        #[block(crate::zone::XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(load_impact_fx_entries(s, links, p)?)] _entries: ();
        }
    }
}

fn load_impact_fx(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    ImpactFxFields::read(s, links).map(|_| ())
}

fn load_impact_fx_entries(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<()> {
    if s.begin_body(p.at(4))? {
        let arr = s.alloc_load(4, sz::FX_IMPACT_ENTRY * sz::FX_IMPACT_ENTRY_COUNT)?;
        for i in 0..sz::FX_IMPACT_ENTRY_COUNT {
            let e = arr.at(i * sz::FX_IMPACT_ENTRY);
            for j in 0..sz::SURF_TYPE_NUM {
                asset_ptr_at(s, links, AssetType::Fx, e.at(j * 4))?;
            }
            for j in 0..sz::FX_IMPACT_FLESH_COUNT {
                asset_ptr_at(s, links, AssetType::Fx, e.at(124 + j * 4))?;
            }
        }
        if let ZonePtr::Offset(name) = s.ptr_at(p, 0)? {
            links.capture_impact_fx(s, s.resolve_alias(name), arr)?;
        }
    }
    Ok(())
}

macro_rules! offset_allocation {
    ($s:ident, $p:ident) => {{
        let _ = $p;
        Ok(true)
    }};
}
fastfile_iw4::impl_fastfile_array_helpers!(offset_allocation);

pub(crate) fn runtime_array(
    s: &mut ZoneStream<'_>,
    slot: Ptr,
    align: usize,
    bytes: usize,
) -> Result<Option<Ptr>> {
    s.push(crate::zone::XFILE_BLOCK_RUNTIME)?;
    let body = always_array(s, slot, align, bytes)?;
    s.pop()?;
    Ok(body)
}
