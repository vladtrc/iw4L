use super::snd::follow_snd_alias_custom;
use super::{AssetLinkSink, asset_ptr_at, follow_name};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, XFILE_BLOCK_VIRTUAL, ZoneStream};

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct VehicleFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, s.layout(sz::VEHICLE_DEF, 1336));
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name: Option<Ptr>;
            #[string(s.layout(8, 16))] _type: Option<Ptr>;
            #[custom(follow_name(s, p.at(s.layout(172, 184)), s.layout(4, 8))?)] _phys_name: ();
            #[custom(asset_ptr_at(s, links, AssetType::PhysPreset, p.at(s.layout(172, 184) + s.layout(8, 16)))?)] _phys_preset: ();
            #[custom(follow_name(s, p.at(s.layout(172, 184)), s.layout(12, 24))?)] _phys_misc: ();
            #[string(s.layout(640, 672))] _weapon_name: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Weapon, p.at(s.layout(644, 680)))?)] _weapon: ();
            #[custom(follow_snd_aliases(s, p, &[s.layout(684, 728), s.layout(688, 736)])?)] _sounds1: ();
            #[custom(load_vehicle_assets(s, links, AssetType::Fx, p, &[s.layout(720, 776), s.layout(724, 784)])?)] _effects: ();
            #[custom(load_vehicle_assets(s, links, AssetType::Material, p, &[s.layout(728, 792), s.layout(732, 800), s.layout(736, 808), s.layout(740, 816)])?)] _materials: ();
            #[custom(follow_snd_aliases(s, p, &[s.layout(752, 832), s.layout(756, 840), s.layout(760, 848), s.layout(764, 856), s.layout(776, 872), s.layout(780, 880), s.layout(784, 888), s.layout(788, 896), s.layout(800, 912), s.layout(804, 920), s.layout(808, 928), s.layout(816, 944), s.layout(820, 952), s.layout(824, 960), s.layout(828, 968), s.layout(836, 984), s.layout(844, 1000), s.layout(852, 1016), s.layout(860, 1032), s.layout(868, 1048)])?)] _sounds2: ();
            #[string(s.layout(876, 1064))] _surface_sound_name: Option<Ptr>;
            #[custom(follow_surface_sounds(s, p)?)] _surface_sounds: ();
        }
    }
}

pub(super) fn load_vehicle(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    VehicleFields::read(s, links).map(|_| ())
}

fn follow_snd_aliases(s: &mut ZoneStream<'_>, p: Ptr, offsets: &[usize]) -> Result<()> {
    for &offset in offsets {
        follow_snd_alias_custom(s, p.at(offset))?;
    }
    Ok(())
}

fn follow_surface_sounds(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    let start = s.layout(880, 1072);
    let width = s.pointer_bytes();
    for i in 0..sz::VEHICLE_SURFACE_SND_COUNT {
        follow_snd_alias_custom(s, p.at(start + i * width))?;
    }
    Ok(())
}

fn load_vehicle_assets(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    ty: AssetType,
    p: Ptr,
    offsets: &[usize],
) -> Result<()> {
    for &offset in offsets {
        asset_ptr_at(s, links, ty, p.at(offset))?;
    }
    Ok(())
}
