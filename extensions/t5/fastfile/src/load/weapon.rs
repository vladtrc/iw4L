use super::{AssetLinkSink, asset_ptr_at, follow_name, load_asset_at_observed};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{
    FLAME_TABLE_MATERIAL_COUNT, Ptr, Result, WeaponGeometry, XFILE_BLOCK_VIRTUAL, ZonePtr,
    ZoneStream,
};

type WeaponBodyOutput = (BodyCombat, Option<Ptr>, WeaponAssets);

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct WeaponVariantFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, sz::WEAPON_VARIANT_DEF);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name_string: Option<Ptr>;
            #[custom(load_weapon_body(s, links, p)?)] body: WeaponBodyOutput;
            #[string(0xc)] _display_name_string: Option<Ptr>;
            #[string(0x14)] alternate_weapon_name: Option<Ptr>;
            #[custom(follow_string_array(s, p, 0x10, sz::WEAPON_XANIM_COUNT)?)] sz_xanims: Option<Ptr>;
            #[array((sz::WEAPON_VARIANT_HIDE_TAGS_OFF, 2, 2, sz::WEAPON_HIDE_TAG_COUNT))] _hide_tag_array: Option<Ptr>;
            #[custom(resolved_offset(s, p, sz::WEAPON_VARIANT_HIDE_TAGS_OFF)?)] hide_tags: Option<Ptr>;
            #[string(0x40)] _prop1: Option<Ptr>;
            #[string(0x48)] _prop2: Option<Ptr>;
            #[custom(follow_material_name(s, links, p.at(0x8c))?)] overlay_material_name: Option<Ptr>;
            #[custom(follow_material_name(s, links, p.at(0x90))?)] overlay_material_lowres_name: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(0x94))?)] _overlay_reticle: ();
            #[custom(resolved_offset(s, p, 0)?)] name: Option<Ptr>;
            #[custom(s.i32_at(p, sz::WEAPON_VARIANT_CLIP_SIZE_OFF)?)] clip_size: i32;
            #[custom(resolved_offset(s, p, 12)?)] display_name: Option<Ptr>;
        }
    }
}

fastfile_iw4::zone_struct! {
    #[family(t5)]
    struct WeaponDefFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        embedded(s, p);
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(follow_xmodel_array(s, links, p, 0x4)?)] gun: Option<Ptr>;
            #[custom(follow_xmodel_ptr(s, links, p.at(0x8))?)] hand: Option<Ptr>;
            #[string(0xc)] _anim_name: Option<Ptr>;
            #[array((0x10, 2, 2, sz::WEAPON_NOTETRACK_COUNT))] _notetracks1: Option<Ptr>;
            #[array((0x14, 2, 2, sz::WEAPON_NOTETRACK_COUNT))] _notetracks2: Option<Ptr>;
            #[string(0x3c)] _player_anim_type: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Fx, p.at(0x74))?)] _view_flash: ();
            #[custom(asset_ptr_at(s, links, AssetType::Fx, p.at(0x78))?)] _world_flash: ();
            #[custom(follow_names(s, p, &WEAPON_SOUND_NAME_OFFS)?)] _sound_names: ();
            #[custom(follow_string_array(s, p, 0x174, sz::WEAPON_BOUNCE_SOUND_COUNT)?)] _bounce_sounds: Option<Ptr>;
            #[custom(follow_names(s, p, &[0x178, 0x17c, 0x180])?)] _misc_names1: ();
            #[custom(load_fx(s, links, p, &[0x190, 0x194, 0x198, 0x19c])?)] _proj_effects: ();
            #[custom(follow_material_name(s, links, p.at(0x1a0))?)] reticle_center: Option<Ptr>;
            #[custom(follow_material_name(s, links, p.at(0x1a4))?)] reticle_side: Option<Ptr>;
            #[custom(follow_xmodel_array(s, links, p, 0x30c)?)] world: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::XModel, p.at(0x310))?)] _world_model_additional: ();
            #[custom(follow_xmodel_ptr(s, links, p.at(0x314))?)] rocket: Option<Ptr>;
            #[custom(load_xmodels(s, links, p, &[0x318, 0x31c])?)] _additional_models: ();
            #[custom(load_materials(s, links, p, &[0x320, 0x330])?)] _materials1: ();
            #[string(0x34c)] _ammo_counter_clip: Option<Ptr>;
            #[custom(follow_names(s, p, &[0x394, 0x398, 0x39c, 0x3a0, 0x3a4, 0x3a8, 0x48c])?)] _misc_names2: ();
            #[custom(follow_material_name(s, links, p.at(sz::WEAPON_DEF_KILL_ICON_OFF))?)] kill_icon: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(0x328))?)] _material2: ();
            #[custom(follow_names(s, p, &[0x58c, 0x590])?)] _misc_names3: ();
            #[custom(follow_xmodel_ptr(s, links, p.at(0x5e8))?)] projectile: Option<Ptr>;
            #[custom(load_fx(s, links, p, &[0x5f0, 0x5f8, 0x600, 0x608, 0x610, 0x618])?)] _explosion_effects: ();
            #[custom(follow_names(s, p, &[0x61c, 0x620, 0x624, 0x628])?)] _misc_names4: ();
            #[array((sz::WEAPON_DEF_PARALLEL_BOUNCE_OFF, 4, 4, sz::WEAPON_BOUNCE_COEFFICIENT_COUNT))] _parallel_bounce: Option<Ptr>;
            #[array((sz::WEAPON_DEF_PERPENDICULAR_BOUNCE_OFF, 4, 4, sz::WEAPON_BOUNCE_COEFFICIENT_COUNT))] _perpendicular_bounce: Option<Ptr>;
            #[custom(load_fx(s, links, p, &[0x658, 0x674])?)] _effects2: ();
            #[string(0x678)] _proj_explosion_sound: Option<Ptr>;
            #[string(0x714)] _aim_autofire: Option<Ptr>;
            #[custom(s.i32_at(p, 0x72c)?.max(0) as usize)] knot0: usize;
            #[array((0x71c, 4, 8, knot0))] _knot0a: Option<Ptr>;
            #[array((0x724, 4, 8, knot0))] _knot0b: Option<Ptr>;
            #[string(0x718)] _aim_autofire2: Option<Ptr>;
            #[custom(s.i32_at(p, 0x730)?.max(0) as usize)] knot1: usize;
            #[array((0x720, 4, 8, knot1))] _knot1a: Option<Ptr>;
            #[array((0x728, 4, 8, knot1))] _knot1b: Option<Ptr>;
            #[custom(follow_names(s, p, &[0x784, 0x788, 0x79c])?)] _misc_names5: ();
            #[array((sz::WEAPON_DEF_LOCATION_DAMAGE_MULTIPLIERS_OFF, 4, 4, sz::WEAPON_LOCATION_DAMAGE_COUNT))] _location_damage: Option<Ptr>;
            #[custom(follow_names(s, p, &[0x7c0, 0x7c4, 0x7c8, 0x7e8, 0x7ec])?)] _misc_names6: ();
            #[custom(load_flame_tables(s, links, p)?)] flame_materials: [[Option<Ptr>; FLAME_TABLE_MATERIAL_COUNT]; 2];
            #[custom(load_fx(s, links, p, &[0x7f8, 0x7fc])?)] _flame_effects: ();
        }
    }
}

const WEAPON_SOUND_NAME_OFFS: [usize; 62] = [
    0x07c, 0x080, 0x084, 0x088, 0x08c, 0x090, 0x094, 0x098, 0x09c, 0x0a0, 0x0a4, 0x0a8, 0x0ac,
    0x0b0, 0x0b4, 0x0b8, 0x0bc, 0x0c0, 0x0c4, 0x0c8, 0x0cc, 0x0d0, 0x0d4, 0x0d8, 0x0dc, 0x0e0,
    0x0e4, 0x0e8, 0x0ec, 0x0f0, 0x0f4, 0x0f8, 0x0fc, 0x100, 0x104, 0x108, 0x10c, 0x110, 0x114,
    0x118, 0x11c, 0x120, 0x124, 0x128, 0x12c, 0x130, 0x134, 0x138, 0x13c, 0x140, 0x144, 0x148,
    0x14c, 0x150, 0x154, 0x158, 0x15c, 0x160, 0x164, 0x168, 0x16c, 0x170,
];

pub(super) fn load_weapon(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    let fields = WeaponVariantFields::read(s, links)?;
    let p = fields.parent;
    let (combat, weap_def, assets) = fields.body;
    s.record_weapon(WeaponGeometry {
        kill_icon_name: assets.kill_icon,
        overlay_material_name: fields.overlay_material_name,
        overlay_material_lowres_name: fields.overlay_material_lowres_name,
        reticle_center_name: assets.reticle_center,
        reticle_side_name: assets.reticle_side,
        flame_material_names: assets.flame_materials,
        alternate_weapon_name: fields.alternate_weapon_name,
        alternate_raise_time_ms: s.i32_at(p, 0x3c)?,
        alternate_drop_time_ms: weap_def
            .map(|body| s.i32_at(body, 0x400))
            .transpose()?
            .unwrap_or(0),
        name: fields.name,
        display_name: fields.display_name,
        weap_def,
        gun_xmodel_name: assets.gun,
        hand_xmodel_name: assets.hand,
        rocket_model_name: assets.rocket,
        projectile_model_name: assets.projectile,
        world_model_name: assets.world,
        move_speed_scale: combat.move_speed_scale,
        ads_move_speed_scale: combat.ads_move_speed_scale,
        weap_type: combat.weap_type,
        weap_class: combat.weap_class,
        fire_type: combat.fire_type,
        fire_time_ms: combat.fire_time_ms,
        rechamber_time_ms: combat.rechamber_time_ms,
        drop_time_ms: combat.drop_time_ms,
        raise_time_ms: combat.raise_time_ms,
        bolt_action: combat.bolt_action,
        clip_size: fields.clip_size,
        sz_xanims: fields.sz_xanims,
        hide_tags: fields.hide_tags,
        variant: Some(p),
    });
    Ok(())
}

fn load_weapon_body(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<WeaponBodyOutput> {
    match s.ptr_at(p, 0x8)? {
        ZonePtr::Offset(q) => {
            s.note_offset(q);
            let body = s.resolve_alias(q);
            Ok((
                read_body_combat(s, body)?,
                Some(body),
                WeaponAssets {
                    kill_icon: material_name_at(s, links, body.at(sz::WEAPON_DEF_KILL_ICON_OFF)),
                    reticle_center: material_name_at(s, links, body.at(0x1a0)),
                    reticle_side: material_name_at(s, links, body.at(0x1a4)),
                    flame_materials: [0x7f0, 0x7f4].map(|off| match s.ptr_at(body, off) {
                        Ok(ZonePtr::Offset(t)) => {
                            let table = s.resolve_alias(t);
                            FLAME_TABLE_MATERIAL_OFFS
                                .map(|m| material_name_at(s, links, table.at(m)))
                        }
                        _ => [None; FLAME_TABLE_MATERIAL_COUNT],
                    }),
                    ..WeaponAssets::default()
                },
            ))
        }
        _ if s.begin_body(p.at(0x8))? => {
            let body = s.alloc_load(4, sz::WEAPON_DEF)?;
            s.fixup_slot(p.at(0x8), body)?;
            let assets = load_weapon_def(s, links, body)?;
            Ok((read_body_combat(s, body)?, Some(body), assets))
        }
        _ => Ok((BodyCombat::default(), None, WeaponAssets::default())),
    }
}

fn resolved_offset(s: &ZoneStream<'_>, p: Ptr, offset: usize) -> Result<Option<Ptr>> {
    Ok(match s.ptr_at(p, offset)? {
        ZonePtr::Offset(q) => Some(s.resolve_alias(q)),
        _ => None,
    })
}

fn load_weapon_def(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<WeaponAssets> {
    let fields = WeaponDefFields::read(s, p, links)?;
    Ok(WeaponAssets {
        kill_icon: fields.kill_icon,
        gun: fields.gun,
        hand: fields.hand,
        rocket: fields.rocket,
        projectile: fields.projectile,
        world: fields.world,
        reticle_center: fields.reticle_center,
        reticle_side: fields.reticle_side,
        flame_materials: fields.flame_materials,
    })
}

fn follow_names(s: &mut ZoneStream<'_>, p: Ptr, offsets: &[usize]) -> Result<()> {
    for &offset in offsets {
        follow_name(s, p, offset)?;
    }
    Ok(())
}

fn load_fx(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    offsets: &[usize],
) -> Result<()> {
    for &offset in offsets {
        asset_ptr_at(s, links, AssetType::Fx, p.at(offset))?;
    }
    Ok(())
}

fn load_xmodels(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    offsets: &[usize],
) -> Result<()> {
    for &offset in offsets {
        asset_ptr_at(s, links, AssetType::XModel, p.at(offset))?;
    }
    Ok(())
}

fn load_materials(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    offsets: &[usize],
) -> Result<()> {
    for &offset in offsets {
        asset_ptr_at(s, links, AssetType::Material, p.at(offset))?;
    }
    Ok(())
}

fn load_flame_tables(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<[[Option<Ptr>; FLAME_TABLE_MATERIAL_COUNT]; 2]> {
    let mut materials = [[None; FLAME_TABLE_MATERIAL_COUNT]; 2];
    for (view, offset) in [0x7f0, 0x7f4].into_iter().enumerate() {
        materials[view] = if s.begin_body(p.at(offset))? {
            let table = s.alloc_load(4, sz::FLAME_TABLE)?;
            s.fixup_slot(p.at(offset), table)?;
            load_flame_table(s, links, table)?
        } else {
            match s.ptr_at(p, offset)? {
                ZonePtr::Offset(t) => {
                    let table = s.resolve_alias(t);
                    FLAME_TABLE_MATERIAL_OFFS.map(|m| material_name_at(s, links, table.at(m)))
                }
                _ => [None; FLAME_TABLE_MATERIAL_COUNT],
            }
        };
    }
    Ok(materials)
}

fn follow_string_array(
    s: &mut ZoneStream<'_>,
    p: Ptr,
    field: usize,
    count: usize,
) -> Result<Option<Ptr>> {
    match s.ptr_at(p, field)? {
        ZonePtr::Null => Ok(None),
        ZonePtr::Offset(q) => {
            s.note_offset(q);
            Ok(Some(s.resolve_alias(q)))
        }
        _ => {
            if !s.begin_body(p.at(field))? {
                return Ok(None);
            }
            let arr = s.alloc_load(4, 4 * count)?;
            s.fixup_slot(p.at(field), arr)?;
            for i in 0..count {
                s.follow_string(arr, i * 4)?;
            }
            Ok(Some(arr))
        }
    }
}

fn follow_xmodel_array(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    field: usize,
) -> Result<Option<Ptr>> {
    match s.ptr_at(p, field)? {
        ZonePtr::Null => Ok(None),
        ZonePtr::Offset(q) => {
            s.note_offset(q);
            let arr = s.resolve_alias(q);
            Ok(match s.ptr_at(arr, 0)? {
                ZonePtr::Offset(m) => {
                    let body = s.resolve_alias(m);
                    links
                        .xmodel_name_ptr(body)
                        .or_else(|| links.xmodel_name_ptr(m))
                }
                _ => None,
            })
        }
        _ => {
            if !s.begin_body(p.at(field))? {
                return Ok(None);
            }
            let arr = s.alloc_load(4, 4 * sz::WEAPON_GUN_MODEL_COUNT)?;
            s.fixup_slot(p.at(field), arr)?;
            let mut first_name = None;
            for i in 0..sz::WEAPON_GUN_MODEL_COUNT {
                let slot = arr.at(i * 4);
                let loaded = load_asset_at_observed(s, AssetType::XModel, slot, links)?;
                if i == 0 {
                    first_name = if loaded {
                        s.latest_xmodel().and_then(|g| g.name)
                    } else {
                        match s.ptr_at(slot, 0)? {
                            ZonePtr::Offset(q) => {
                                let body = s.resolve_alias(q);
                                links
                                    .xmodel_name_ptr(body)
                                    .or_else(|| links.xmodel_name_ptr(q))
                                    .or_else(|| links.xmodel_name_ptr(slot))
                            }
                            _ => None,
                        }
                    };
                }
            }
            Ok(first_name)
        }
    }
}

fn follow_xmodel_ptr(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
) -> Result<Option<Ptr>> {
    let loaded = load_asset_at_observed(s, AssetType::XModel, slot, links)?;
    if loaded && let Some(name) = s.latest_xmodel().and_then(|g| g.name) {
        return Ok(Some(name));
    }
    Ok(links
        .xmodel_name_ptr(slot)
        .or_else(|| match s.ptr_at(slot, 0).ok()? {
            ZonePtr::Offset(q) => {
                let body = s.resolve_alias(q);
                links
                    .xmodel_name_ptr(body)
                    .or_else(|| links.xmodel_name_ptr(q))
            }
            _ => None,
        }))
}

const FLAME_TABLE_MATERIAL_OFFS: [usize; FLAME_TABLE_MATERIAL_COUNT] =
    [0x1ac, 0x1b0, 0x1b4, 0x1b8, 0x1bc, 0x1c0, 0x1c4, 0x1c8];

fn load_flame_table(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<[Option<Ptr>; FLAME_TABLE_MATERIAL_COUNT]> {
    follow_name(s, p, 0x1a8)?;
    let mut names = [None; FLAME_TABLE_MATERIAL_COUNT];
    for (name, off) in names.iter_mut().zip(FLAME_TABLE_MATERIAL_OFFS) {
        *name = follow_material_name(s, links, p.at(off))?;
    }
    for off in [0x1cc, 0x1d0, 0x1d4, 0x1d8] {
        follow_name(s, p, off)?;
    }
    Ok(names)
}

#[derive(Clone, Copy, Debug, Default)]
struct BodyCombat {
    move_speed_scale: f32,
    ads_move_speed_scale: f32,
    weap_type: i32,
    weap_class: i32,
    fire_type: i32,
    fire_time_ms: i32,
    rechamber_time_ms: i32,
    drop_time_ms: i32,
    raise_time_ms: i32,
    bolt_action: bool,
}

fn read_body_combat(s: &ZoneStream<'_>, body: Ptr) -> Result<BodyCombat> {
    Ok(BodyCombat {
        move_speed_scale: s.f32_at(body, sz::WEAPON_MOVE_SPEED_SCALE_OFF)?,
        ads_move_speed_scale: s.f32_at(body, sz::WEAPON_ADS_MOVE_SPEED_SCALE_OFF)?,
        weap_type: s.i32_at(body, sz::WEAPON_TYPE_OFF)?,
        weap_class: s.i32_at(body, sz::WEAPON_CLASS_OFF)?,
        fire_type: s.i32_at(body, sz::WEAPON_FIRE_TYPE_OFF)?,
        fire_time_ms: s.i32_at(body, sz::WEAPON_FIRE_TIME_OFF)?,
        rechamber_time_ms: s.i32_at(body, sz::WEAPON_RECHAMBER_TIME_OFF)?,
        drop_time_ms: s.i32_at(body, sz::WEAPON_DROP_TIME_OFF)?,
        raise_time_ms: s.i32_at(body, sz::WEAPON_RAISE_TIME_OFF)?,
        bolt_action: s.u8_at(body, sz::WEAPON_BOLT_ACTION_OFF)? != 0,
    })
}

fn material_name_at(s: &ZoneStream<'_>, links: &dyn AssetLinkSink, slot: Ptr) -> Option<Ptr> {
    match s.ptr_at(slot, 0).ok()? {
        ZonePtr::Null => None,
        ZonePtr::Offset(target) => links
            .material_name_ptr(target)
            .or_else(|| links.material_name_ptr(slot)),
        ZonePtr::Following | ZonePtr::Insert => links.material_name_ptr(slot),
    }
}

fn follow_material_name(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    slot: Ptr,
) -> Result<Option<Ptr>> {
    if load_asset_at_observed(s, AssetType::Material, slot, links)? {
        Ok(s.latest_material().and_then(|g| g.name))
    } else {
        Ok(material_name_at(s, links, slot))
    }
}

#[derive(Default)]
struct WeaponAssets {
    kill_icon: Option<Ptr>,
    gun: Option<Ptr>,
    hand: Option<Ptr>,
    rocket: Option<Ptr>,
    projectile: Option<Ptr>,
    world: Option<Ptr>,
    reticle_center: Option<Ptr>,
    reticle_side: Option<Ptr>,
    flame_materials: [[Option<Ptr>; FLAME_TABLE_MATERIAL_COUNT]; 2],
}
