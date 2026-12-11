use super::attachment::follow_attachment_array;
use super::snd::{follow_snd_alias_array, follow_snd_alias_custom};
use super::{
    AssetLinkSink, asset_ptr_at, follow_name, load_asset_at_durable_slot, load_asset_at_observed,
};
use crate::asset_type::AssetType;
use crate::size as sz;
use crate::zone::{Ptr, Result, WeaponGeometry, XFILE_BLOCK_VIRTUAL, ZonePtr, ZoneStream};

type LoadWeaponDefOutput = Result<(Ptr, Option<Ptr>, Option<Ptr>, Option<Ptr>, Option<Ptr>)>;
type WeaponBodyOutput = (
    Option<Ptr>,
    Option<Ptr>,
    Option<Ptr>,
    Option<Ptr>,
    Option<Ptr>,
    f32,
    f32,
);

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct WeaponCompleteFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        header(s, p, 4, s.layout(sz::WEAPON_COMPLETE, 288));
        ai_knots: usize = s.u16_at(p, s.layout(168, 260))? as usize;
        player_knots: usize = s.u16_at(p, s.layout(170, 262))? as usize;
        weap_def_off: usize = s.layout(4, 8);
        #[block(XFILE_BLOCK_VIRTUAL)]
        {
            #[string(0)] _name_string: Option<Ptr>;
            #[custom(load_weapon_body(s, links, p, weap_def_off, ai_knots, player_knots)?)] body: WeaponBodyOutput;
            #[custom(s.walk_stage = "weapon.complete")] _complete_stage: ();
            #[string(s.layout(8, 16))] _display_name_string: Option<Ptr>;
            #[custom(load_hide_tags(s, p)?)] hide_tags: Option<Ptr>;
            #[custom(follow_attachment_array(s, links, p, s.layout(16, 32), sz::WEAPON_SCOPE_COUNT)?)] _scope_attachments: ();
            #[custom(follow_attachment_array(s, links, p, s.layout(20, 40), sz::WEAPON_UNDERBARREL_COUNT)?)] _underbarrel_attachments: ();
            #[custom(follow_attachment_array(s, links, p, s.layout(24, 48), sz::WEAPON_OTHER_ATTACH_COUNT)?)] _other_attachments: ();
            #[custom(attachment_slot_names(s, p))] attachments: [Option<Ptr>; sz::WEAPON_ATTACHMENT_SLOT_COUNT];
            #[custom(follow_string_array(s, p, s.layout(28, 56), sz::WEAPON_ANIM_COUNT)?)] sz_xanims: Option<Ptr>;
            #[custom(s.i32_at(p, s.layout(sz::WEAPON_COMPLETE_ANIM_OVERRIDE_COUNT_OFF, 64))?.max(0) as usize)] anim_override_count: usize;
            #[custom(load_anim_overrides(s, p, anim_override_count)?)] _anim_override_rows: ();
            #[custom(resolved_alias(s, p, s.layout(sz::WEAPON_COMPLETE_ANIM_OVERRIDES_OFF, 72))?)] anim_overrides: Option<Ptr>;
            #[custom(s.i32_at(p, s.layout(sz::WEAPON_COMPLETE_SOUND_OVERRIDE_COUNT_OFF, 80))?.max(0) as usize)] sound_override_count: usize;
            #[custom(load_sound_overrides(s, p, sound_override_count)?)] _sound_override_rows: ();
            #[custom(resolved_alias(s, p, s.layout(sz::WEAPON_COMPLETE_SOUND_OVERRIDES_OFF, 88))?)] sound_overrides: Option<Ptr>;
            #[custom(s.i32_at(p, s.layout(48, 96))?.max(0) as usize)] fx_override_count: usize;
            #[custom(load_fx_overrides(s, links, p, fx_override_count)?)] _fx_override_rows: ();
            #[custom(s.i32_at(p, s.layout(sz::WEAPON_COMPLETE_RELOAD_OVERRIDE_COUNT_OFF, 112))?.max(0) as usize)] reload_override_count: usize;
            #[custom(load_reload_overrides(s, p, reload_override_count)?)] _reload_override_rows: ();
            #[custom(s.i32_at(p, s.layout(64, 128))?.max(0) as usize)] note_track_override_count: usize;
            #[custom(load_note_overrides(s, p, note_track_override_count)?)] _note_override_rows: ();
            #[string(s.layout(116, 192))] alternate_weapon_name: Option<Ptr>;
            #[custom(load_kill_icon(s, links, p)?)] kill_icon: (Option<Ptr>, Option<Ptr>);
            #[custom(asset_ptr_at(s, links, AssetType::Material, p.at(s.layout(136, 224)))?)] _overlay_material: ();
            #[array((s.layout(172, 264), 4, 8, ai_knots))] _ai_knots: Option<Ptr>;
            #[array((s.layout(176, 272), 4, 8, player_knots))] _player_knots: Option<Ptr>;
            #[custom(resolved_alias(s, p, 0)?)] name: Option<Ptr>;
        }
    }
}

pub(super) fn load_weapon(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink) -> Result<()> {
    s.walk_stage = "weapon";
    let fields = WeaponCompleteFields::read(s, links)?;
    let p = fields.parent;
    let (
        weap_def,
        gun_xmodel_name,
        hand_xmodel_name,
        world_model_name,
        knife_xmodel_name,
        move_speed_scale,
        ads_move_speed_scale,
    ) = fields.body;
    let (weap_type, weap_class, fire_type) = match weap_def {
        Some(body) => (
            s.i32_at(body, s.layout(sz::WEAPON_DEF_WEAP_TYPE_OFF, 84))?,
            s.i32_at(body, s.layout(sz::WEAPON_DEF_WEAP_CLASS_OFF, 88))?,
            s.i32_at(body, s.layout(sz::WEAPON_DEF_FIRE_TYPE_OFF, 100))?,
        ),
        None => (0, 0, 0),
    };
    let (ads_zoom_in_frac, ads_zoom_out_frac, ads_in_rate, ads_out_rate) = match weap_def {
        Some(body) => (
            s.f32_at(body, s.layout(sz::WEAPON_DEF_ADS_ZOOM_IN_FRAC_OFF, 1344))
                .unwrap_or(0.0),
            s.f32_at(body, s.layout(sz::WEAPON_DEF_ADS_ZOOM_OUT_FRAC_OFF, 1348))
                .unwrap_or(0.0),
            s.f32_at(body, s.layout(sz::WEAPON_DEF_ADS_IN_RATE_OFF, 2136))
                .unwrap_or(0.0),
            s.f32_at(body, s.layout(sz::WEAPON_DEF_ADS_OUT_RATE_OFF, 2140))
                .unwrap_or(0.0),
        ),
        None => (0.0, 0.0, 0.0, 0.0),
    };
    let ads_zoom_fov = s.f32_at(p, s.layout(sz::WEAPON_COMPLETE_ADS_ZOOM_FOV_OFF, 144))?;
    let display_name = match s.ptr_at(p, s.layout(8, 16))? {
        ZonePtr::Offset(q) => Some(s.resolve_alias(q)),
        _ => None,
    };

    let (ads_overlay_width, ads_overlay_height, overlay_reticle, overlay_interface) = match weap_def
    {
        Some(body) => (
            s.f32_at(body, s.layout(sz::WEAPON_DEF_OVERLAY_WIDTH_OFF, 1388))
                .unwrap_or(0.0),
            s.f32_at(body, s.layout(sz::WEAPON_DEF_OVERLAY_HEIGHT_OFF, 1392))
                .unwrap_or(0.0),
            s.i32_at(body, s.layout(sz::WEAPON_DEF_OVERLAY_RETICLE_OFF, 1384))
                .unwrap_or(0),
            s.i32_at(body, s.layout(sz::WEAPON_DEF_OVERLAY_INTERFACE_OFF, 1404))
                .unwrap_or(0),
        ),
        None => (0.0, 0.0, 0, 0),
    };
    let rocket_model_name = match weap_def {
        Some(body) => xmodel_name(s, links, body.at(s.layout(488, 768))),
        None => None,
    };
    let projectile_model_name = match weap_def {
        Some(body) => xmodel_name(s, links, body.at(s.layout(1304, 1672))),
        None => None,
    };
    let overlay_material_names = core::array::from_fn(|index| {
        let body = weap_def?;
        super::material_name_at(
            s,
            links,
            body.at(s.layout(sz::WEAPON_DEF_OVERLAY_SHADER_OFF, 1352) + index * s.pointer_bytes()),
        )
    });
    let fx_overrides = resolved_alias(s, p, s.layout(52, 104))?;
    let reload_overrides = resolved_alias(
        s,
        p,
        s.layout(sz::WEAPON_COMPLETE_RELOAD_OVERRIDES_OFF, 120),
    )?;
    let note_track_overrides = resolved_alias(s, p, s.layout(68, 136))?;
    s.record_weapon(WeaponGeometry {
        overlay_material_names,
        rocket_model_name,
        projectile_model_name,
        alternate_weapon_name: fields.alternate_weapon_name,
        alternate_raise_time_ms: s.i32_at(p, s.layout(124, 208))?,
        alternate_drop_time_ms: weap_def
            .map(|body| s.i32_at(body, s.layout(0x298, 1000)))
            .transpose()?
            .unwrap_or(0),
        name: fields.name,
        kill_icon_slot: fields.kill_icon.0,
        kill_icon: fields.kill_icon.1,
        display_name,
        weap_def,
        gun_xmodel_name,
        gun_xmodel_names: weap_def.map_or([None; sz::ATTACH_MODEL_COUNT], |body| {
            xmodel_array_names(s, links, body, s.layout(4, 8))
        }),
        hand_xmodel_name,
        world_model_name,
        world_model_names: weap_def.map_or([None; sz::ATTACH_MODEL_COUNT], |body| {
            xmodel_array_names(
                s,
                links,
                body,
                s.layout(sz::WEAPON_DEF_WORLD_MODEL_OFF, 752),
            )
        }),
        knife_xmodel_name,
        hide_tags: fields.hide_tags,
        sz_xanims: fields.sz_xanims,
        ads_view_kick_center_speed: s.f32_at(
            p,
            s.layout(sz::WEAPON_COMPLETE_ADS_VIEW_KICK_CENTER_SPEED_OFF, 180),
        )?,
        hip_view_kick_center_speed: s.f32_at(
            p,
            s.layout(sz::WEAPON_COMPLETE_HIP_VIEW_KICK_CENTER_SPEED_OFF, 184),
        )?,
        ads_zoom_fov,
        ads_zoom_in_frac,
        ads_zoom_out_frac,
        ads_in_rate,
        ads_out_rate,
        ads_trans_in_time_ms: s
            .i32_at(p, s.layout(sz::WEAPON_COMPLETE_ADS_TRANS_IN_TIME_OFF, 148))?,
        ads_trans_out_time_ms: s
            .i32_at(p, s.layout(sz::WEAPON_COMPLETE_ADS_TRANS_OUT_TIME_OFF, 152))?,
        penetrate_multiplier: s.f32_at(
            p,
            s.layout(sz::WEAPON_COMPLETE_PENETRATE_MULTIPLIER_OFF, 176),
        )?,
        motion_tracker: s.u8_at(p, s.layout(sz::WEAPON_COMPLETE_MOTION_TRACKER_OFF, 280))? != 0,
        fire_time_ms: s.i32_at(p, s.layout(sz::WEAPON_COMPLETE_FIRE_TIME_OFF, 164))?,
        clip_size: s.i32_at(p, s.layout(sz::WEAPON_COMPLETE_CLIP_OFF, 156))?,
        impact_type: s.i32_at(p, s.layout(sz::WEAPON_COMPLETE_IMPACT_TYPE_OFF, 160))?,
        weap_type,
        weap_class,
        fire_type,
        move_speed_scale,
        ads_move_speed_scale,
        ads_overlay_width,
        ads_overlay_height,
        overlay_reticle,
        overlay_interface,
        attachments: fields.attachments,
        anim_override_count: fields.anim_override_count as i32,
        anim_overrides: fields.anim_overrides,
        sound_override_count: fields.sound_override_count as i32,
        sound_overrides: fields.sound_overrides,
        fx_override_count: fields.fx_override_count as i32,
        overrides: fx_overrides,
        reload_override_count: fields.reload_override_count as i32,
        reload_overrides,
        note_track_override_count: fields.note_track_override_count as i32,
        note_track_overrides,
    });
    Ok(())
}

fn load_weapon_body(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    def_offset: usize,
    ai_knots: usize,
    player_knots: usize,
) -> Result<WeaponBodyOutput> {
    match s.ptr_at(p, def_offset)? {
        ZonePtr::Offset(q) => {
            s.note_offset(q);
            let body = s.resolve_alias(q);
            Ok((
                Some(body),
                xmodel_array_name(s, links, body, s.layout(4, 8)),
                xmodel_name(s, links, body.at(s.layout(8, 16))),
                xmodel_array_name(
                    s,
                    links,
                    body,
                    s.layout(sz::WEAPON_DEF_WORLD_MODEL_OFF, 752),
                ),
                xmodel_name(
                    s,
                    links,
                    body.at(s.layout(sz::WEAPON_DEF_KNIFE_MODEL_OFF, 776)),
                ),
                s.f32_at(body, s.layout(sz::WEAPON_DEF_MOVE_SPEED_OFF, 1332))?,
                s.f32_at(body, s.layout(sz::WEAPON_DEF_ADS_MOVE_SPEED_OFF, 1336))?,
            ))
        }
        _ if s.begin_body(p.at(def_offset))? => {
            let (body, gun, hand, world, knife) =
                load_weapon_def(s, links, ai_knots, player_knots)?;
            Ok((
                Some(body),
                gun,
                hand,
                world,
                knife,
                s.f32_at(body, s.layout(sz::WEAPON_DEF_MOVE_SPEED_OFF, 1332))?,
                s.f32_at(body, s.layout(sz::WEAPON_DEF_ADS_MOVE_SPEED_OFF, 1336))?,
            ))
        }
        _ => Ok((None, None, None, None, None, 0.0, 0.0)),
    }
}

fn resolved_alias(s: &ZoneStream<'_>, p: Ptr, field: usize) -> Result<Option<Ptr>> {
    Ok(match s.ptr_at(p, field)? {
        ZonePtr::Offset(q) => Some(s.resolve_alias(q)),
        _ => None,
    })
}

fn load_hide_tags(s: &mut ZoneStream<'_>, p: Ptr) -> Result<Option<Ptr>> {
    let field = s.layout(sz::WEAPON_COMPLETE_HIDE_TAGS_OFF, 24);
    follow_script_string_array(s, p, field, sz::WEAPON_HIDE_TAG_COUNT)?;
    resolved_alias(s, p, field)
}

fn load_anim_overrides(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<()> {
    let field = s.layout(sz::WEAPON_COMPLETE_ANIM_OVERRIDES_OFF, 72);
    if s.begin_body(p.at(field))? {
        let row = s.layout(sz::ANIM_OVERRIDE_ENTRY, 40);
        let rows = s.alloc_load(4, row * count)?;
        s.fixup_slot(p.at(field), rows)?;
        for i in 0..count {
            load_anim_override(s, rows.at(i * row))?;
        }
    }
    Ok(())
}

fn load_sound_overrides(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<()> {
    let field = s.layout(sz::WEAPON_COMPLETE_SOUND_OVERRIDES_OFF, 88);
    if s.begin_body(p.at(field))? {
        let row = s.layout(sz::SOUND_OVERRIDE_ENTRY, 32);
        let rows = s.alloc_load(4, row * count)?;
        s.fixup_slot(p.at(field), rows)?;
        for i in 0..count {
            load_sound_override(s, rows.at(i * row))?;
        }
    }
    Ok(())
}

fn load_fx_overrides(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
    count: usize,
) -> Result<()> {
    let field = s.layout(52, 104);
    if s.begin_body(p.at(field))? {
        let row = s.layout(sz::FX_OVERRIDE_ENTRY, 32);
        let rows = s.alloc_load(4, row * count)?;
        s.fixup_slot(p.at(field), rows)?;
        for i in 0..count {
            load_fx_override(s, links, rows.at(i * row))?;
        }
    }
    Ok(())
}

fn load_reload_overrides(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<()> {
    let field = s.layout(sz::WEAPON_COMPLETE_RELOAD_OVERRIDES_OFF, 120);
    if s.begin_body(p.at(field))? {
        let rows = s.alloc_load(4, sz::RELOAD_STATE_TIMER_ENTRY * count)?;
        s.fixup_slot(p.at(field), rows)?;
    }
    Ok(())
}

fn load_note_overrides(s: &mut ZoneStream<'_>, p: Ptr, count: usize) -> Result<()> {
    let field = s.layout(68, 136);
    if s.begin_body(p.at(field))? {
        let row = s.layout(sz::NOTE_TRACK_SOUND_ENTRY, 24);
        let rows = s.alloc_load(4, row * count)?;
        s.fixup_slot(p.at(field), rows)?;
        for i in 0..count {
            load_notetrack_override(s, rows.at(i * row))?;
        }
    }
    Ok(())
}

fn load_kill_icon(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    p: Ptr,
) -> Result<(Option<Ptr>, Option<Ptr>)> {
    // WeaponComplete lives in TEMP: retain a slot that outlives the next asset.
    let cell = p.at(s.layout(sz::WEAPON_COMPLETE_KILL_ICON_OFF, 216));
    let referenced = match s.ptr_at(cell, 0)? {
        ZonePtr::Offset(q) => Some(q),
        _ => None,
    };
    Ok(
        match load_asset_at_durable_slot(s, AssetType::Material, cell, links)? {
            Some(Some(insert_slot)) => (Some(insert_slot), None),
            Some(None) => (None, s.latest_material().and_then(|m| m.header)),
            None => (referenced, None),
        },
    )
}

fn attachment_slot_names(
    s: &ZoneStream<'_>,
    complete: Ptr,
) -> [Option<Ptr>; sz::WEAPON_ATTACHMENT_SLOT_COUNT] {
    let mut names = [None; sz::WEAPON_ATTACHMENT_SLOT_COUNT];
    let width = s.pointer_bytes();
    let groups = [
        (s.layout(16, 32), sz::WEAPON_SCOPE_COUNT),
        (s.layout(20, 40), sz::WEAPON_UNDERBARREL_COUNT),
        (s.layout(24, 48), sz::WEAPON_OTHER_ATTACH_COUNT),
    ];
    let mut out = names.iter_mut();
    for (field, count) in groups {
        let arr = match s.ptr_at(complete, field) {
            Ok(ZonePtr::Offset(q)) => Some(s.resolve_alias(q)),
            _ => None,
        };
        for i in 0..count {
            let Some(dest) = out.next() else {
                break;
            };
            let Some(arr) = arr else {
                continue;
            };
            let cell = arr.at(i * width);
            *dest = s
                .attachment_name(cell)
                .or_else(|| match s.ptr_at(cell, 0) {
                    Ok(ZonePtr::Offset(q)) => s
                        .attachment_name(q)
                        .or_else(|| s.attachment_name(s.resolve_alias(q))),
                    _ => None,
                })
                .flatten();
        }
    }
    names
}

fastfile_iw4::zone_struct! {
    #[family(iw5)]
    struct WeaponDefFields {
        stream: ZoneStream<'_>,
        result: Result,
        pointer: Ptr,
        context(links: &mut dyn AssetLinkSink);
        context(ai_knots: usize);
        context(player_knots: usize);
        embedded(s, p);
        {
            #[string(0)] _name: Option<Ptr>;
            #[custom(follow_xmodel_array(s, links, p, s.layout(4, 8))?)] gun: Option<Ptr>;
            #[custom(follow_xmodel_ptr(s, links, p.at(s.layout(8, 16)))?)] hand: Option<Ptr>;
            #[custom(follow_string_array(s, p, s.layout(12, 24), sz::WEAPON_ANIM_COUNT)?)] _xanims1: Option<Ptr>;
            #[custom(follow_string_array(s, p, s.layout(16, 32), sz::WEAPON_ANIM_COUNT)?)] _xanims2: Option<Ptr>;
            #[string(s.layout(20, 40))] _player_anim: Option<Ptr>;
            #[custom(follow_script_string_arrays(s, p, &[(s.layout(24, 48), 24), (s.layout(28, 56), 24), (s.layout(32, 64), 16), (s.layout(36, 72), 16)])?)] _script_strings: ();
            #[custom(load_assets(s, links, AssetType::Fx, p, &[s.layout(72, 112), s.layout(76, 120)])?)] _flash_effects: ();
            #[custom(follow_snd_aliases(s, p, s.layout(80, 128), 48)?)] _sound_aliases: ();
            #[custom(follow_snd_alias_array(s, p, s.layout(272, 512), sz::SURF_TYPE_COUNT)?)] _bounce_sounds: ();
            #[custom(follow_snd_alias_array(s, p, s.layout(276, 520), sz::SURF_TYPE_COUNT)?)] _bounce_sounds_player: ();
            #[custom(load_assets(s, links, AssetType::Fx, p, &[s.layout(280, 528), s.layout(284, 536), s.layout(288, 544), s.layout(292, 552)])?)] _projectile_effects: ();
            #[custom(load_assets(s, links, AssetType::Material, p, &[s.layout(296, 560), s.layout(300, 568)])?)] _reticles: ();
            #[custom(follow_xmodel_array(s, links, p, s.layout(sz::WEAPON_DEF_WORLD_MODEL_OFF, 752))?)] world: Option<Ptr>;
            #[custom(load_assets(s, links, AssetType::XModel, p, &[s.layout(484, 760), s.layout(488, 768)])?)] _rocket_models: ();
            #[custom(follow_xmodel_ptr(s, links, p.at(s.layout(sz::WEAPON_DEF_KNIFE_MODEL_OFF, 776)))?)] knife: Option<Ptr>;
            #[custom(asset_ptr_at(s, links, AssetType::XModel, p.at(s.layout(496, 784)))?)] _knife_model: ();
            #[custom(load_assets(s, links, AssetType::Material, p, &[s.layout(500, 792), s.layout(508, 808), s.layout(516, 824)])?)] _icons: ();
            #[custom(follow_names(s, p, &[s.layout(532, 848), s.layout(540, 864), s.layout(556, 888)])?)] _misc_names1: ();
            #[custom(load_assets(s, links, AssetType::Material, p, &[s.layout(sz::WEAPON_DEF_OVERLAY_SHADER_OFF, 1352), s.layout(sz::WEAPON_DEF_OVERLAY_SHADER_OFF, 1352) + s.pointer_bytes(), s.layout(sz::WEAPON_DEF_OVERLAY_SHADER_OFF, 1352) + 2 * s.pointer_bytes(), s.layout(sz::WEAPON_DEF_OVERLAY_SHADER_OFF, 1352) + 3 * s.pointer_bytes()])?)] _overlay_materials: ();
            #[custom(asset_ptr_at(s, links, AssetType::PhysCollMap, p.at(s.layout(1216, 1576)))?)] _phys_collmap: ();
            #[custom(asset_ptr_at(s, links, AssetType::XModel, p.at(s.layout(1304, 1672)))?)] _projectile_model: ();
            #[custom(load_assets(s, links, AssetType::Fx, p, &[s.layout(1312, 1688), s.layout(1316, 1696)])?)] _projectile_effects2: ();
            #[custom(follow_snd_aliases(s, p, s.layout(1320, 1704), 2)?)] _projectile_sounds: ();
            #[custom(load_sound_tables(s, p)?)] _sound_tables: ();
            #[custom(load_assets(s, links, AssetType::Fx, p, &[s.layout(1360, 1760), s.layout(1364, 1768), s.layout(1392, 1800)])?)] _effects3: ();
            #[custom(follow_snd_alias_custom(s, p.at(s.layout(1396, 1808)))?)] _sound2: ();
            #[string(s.layout(1552, 1968))] _ai_knot_name: Option<Ptr>;
            #[custom(load_knots(s, p, s.layout(1560, 1984), ai_knots)?)] _ai_knots: ();
            #[string(s.layout(1556, 1976))] _player_knot_name: Option<Ptr>;
            #[custom(load_knots(s, p, s.layout(1564, 1992), player_knots)?)] _player_knots: ();
            #[custom(follow_names(s, p, &[s.layout(1644, 2080), s.layout(1648, 2088), s.layout(1680, 2128)])?)] _misc_names2: ();
            #[custom(load_hit_locations(s, p)?)] _hit_locations: ();
            #[custom(follow_names(s, p, &[s.layout(1724, 2184), s.layout(1728, 2192)])?)] _misc_names3: ();
            #[custom(asset_ptr_at(s, links, AssetType::Tracer, p.at(s.layout(1732, 2200)))?)] _tracer: ();
            #[custom(follow_snd_alias_custom(s, p.at(s.layout(1776, 2248)))?)] _sound3: ();
            #[custom(asset_ptr_at(s, links, AssetType::Fx, p.at(s.layout(1780, 2256)))?)] _effect4: ();
            #[string(s.layout(1784, 2264))] _misc_name4: Option<Ptr>;
            #[custom(follow_snd_alias_custom(s, p.at(s.layout(1800, 2288)))?)] _sound4: ();
            #[custom(follow_snd_aliases(s, p, s.layout(1804, 2296), 4)?)] _spin_up_sounds: ();
            #[custom(follow_snd_aliases(s, p, s.layout(1820, 2328), 4)?)] _spin_down_sounds: ();
            #[custom(follow_snd_aliases(s, p, s.layout(1836, 2360), 2)?)] _sounds5: ();
            #[custom(asset_ptr_at(s, links, AssetType::XModel, p.at(s.layout(1952, 2488)))?)] _last_model: ();
        }
    }
}

fn load_weapon_def(
    s: &mut ZoneStream<'_>,
    links: &mut dyn AssetLinkSink,
    ai_knots: usize,
    player_knots: usize,
) -> LoadWeaponDefOutput {
    s.walk_stage = "weapon.def";
    let p = s.alloc_load(4, s.layout(sz::WEAPON_DEF, 2496))?;
    let fields = WeaponDefFields::read(s, p, links, ai_knots, player_knots)?;
    Ok((p, fields.gun, fields.hand, fields.world, fields.knife))
}

fn follow_script_string_arrays(
    s: &mut ZoneStream<'_>,
    p: Ptr,
    arrays: &[(usize, usize)],
) -> Result<()> {
    for &(field, count) in arrays {
        follow_script_string_array(s, p, field, count)?;
    }
    Ok(())
}

fn follow_names(s: &mut ZoneStream<'_>, p: Ptr, offsets: &[usize]) -> Result<()> {
    for &offset in offsets {
        follow_name(s, p, offset)?;
    }
    Ok(())
}

fn follow_snd_aliases(s: &mut ZoneStream<'_>, p: Ptr, start: usize, count: usize) -> Result<()> {
    let width = s.pointer_bytes();
    for i in 0..count {
        follow_snd_alias_custom(s, p.at(start + i * width))?;
    }
    Ok(())
}

fn load_assets(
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

fn load_sound_tables(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    for field in [s.layout(1352, 1744), s.layout(1356, 1752)] {
        if s.begin_body(p.at(field))? {
            let table = s.alloc_load(4, 4 * sz::SURF_TYPE_COUNT)?;
            s.fixup_slot(p.at(field), table)?;
        }
    }
    Ok(())
}

fn load_knots(s: &mut ZoneStream<'_>, p: Ptr, field: usize, count: usize) -> Result<()> {
    if s.begin_body(p.at(field))? {
        s.alloc_load(4, 8 * count)?;
    }
    Ok(())
}

fn load_hit_locations(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    if s.begin_body(p.at(s.layout(1720, 2176)))? {
        s.alloc_load(4, 4 * sz::HITLOC_COUNT)?;
    }
    Ok(())
}

fn load_anim_override(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    follow_name(s, p, s.layout(sz::ANIM_OVERRIDE_OVERRIDE_ANIM_OFF, 8))?;
    follow_name(s, p, s.layout(sz::ANIM_OVERRIDE_ALTMODE_ANIM_OFF, 16))
}

fn load_sound_override(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    follow_snd_alias_custom(s, p.at(s.layout(4, 8)))?;
    follow_snd_alias_custom(s, p.at(s.layout(8, 16)))
}

fn load_fx_override(s: &mut ZoneStream<'_>, links: &mut dyn AssetLinkSink, p: Ptr) -> Result<()> {
    asset_ptr_at(s, links, AssetType::Fx, p.at(s.layout(4, 8)))?;
    asset_ptr_at(s, links, AssetType::Fx, p.at(s.layout(8, 16)))
}

fn load_notetrack_override(s: &mut ZoneStream<'_>, p: Ptr) -> Result<()> {
    follow_script_string_array(s, p, s.layout(4, 8), 24)?;
    follow_script_string_array(s, p, s.layout(8, 16), 24)
}

fn follow_script_string_array(
    s: &mut ZoneStream<'_>,
    p: Ptr,
    field: usize,
    count: usize,
) -> Result<()> {
    match s.ptr_at(p, field)? {
        ZonePtr::Null => Ok(()),
        ZonePtr::Offset(q) => {
            s.note_offset(q);
            Ok(())
        }
        _ => {
            if !s.begin_body(p.at(field))? {
                return Ok(());
            }
            let arr = s.alloc_load(2, 2 * count)?;
            s.fixup_slot(p.at(field), arr)
        }
    }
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
            let width = s.pointer_bytes();
            let arr = s.alloc_load(4, width * count)?;
            s.fixup_slot(p.at(field), arr)?;
            for i in 0..count {
                s.follow_string(arr, i * width)?;
            }
            Ok(Some(arr))
        }
    }
}

fn xmodel_name(s: &ZoneStream<'_>, links: &dyn AssetLinkSink, slot: Ptr) -> Option<Ptr> {
    match s.ptr_at(slot, 0).ok()? {
        ZonePtr::Null => None,
        ZonePtr::Offset(ptr) => links
            .xmodel_name_ptr(s.resolve_alias(ptr))
            .or_else(|| links.xmodel_name_ptr(ptr))
            .or_else(|| links.xmodel_name_ptr(slot)),
        ZonePtr::Following | ZonePtr::Insert => links.xmodel_name_ptr(slot),
    }
}

fn xmodel_array_name(
    s: &ZoneStream<'_>,
    links: &dyn AssetLinkSink,
    body: Ptr,
    field: usize,
) -> Option<Ptr> {
    let ZonePtr::Offset(ptr) = s.ptr_at(body, field).ok()? else {
        return None;
    };
    xmodel_name(s, links, s.resolve_alias(ptr))
}

fn xmodel_array_names(
    s: &ZoneStream<'_>,
    links: &dyn AssetLinkSink,
    body: Ptr,
    field: usize,
) -> [Option<Ptr>; sz::ATTACH_MODEL_COUNT] {
    let Ok(ZonePtr::Offset(ptr)) = s.ptr_at(body, field) else {
        return [None; sz::ATTACH_MODEL_COUNT];
    };
    let array = s.resolve_alias(ptr);
    core::array::from_fn(|index| xmodel_name(s, links, array.at(index * s.pointer_bytes())))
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
            Ok(xmodel_name(s, links, arr))
        }
        _ => {
            if !s.begin_body(p.at(field))? {
                return Ok(None);
            }
            let width = s.pointer_bytes();
            let arr = s.alloc_load(4, width * sz::ATTACH_MODEL_COUNT)?;
            s.fixup_slot(p.at(field), arr)?;
            let mut first_name = None;
            for i in 0..sz::ATTACH_MODEL_COUNT {
                let slot = arr.at(i * width);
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
