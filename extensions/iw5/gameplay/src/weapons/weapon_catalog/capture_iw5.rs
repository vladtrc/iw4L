use super::*;
use asset_material::AssetPointerIdentity;
use ext_iw5_fastfile::{
    Ptr, ScriptStringMap, ScriptStrings, WeaponGeometry, ZonePtr, ZoneStream, size as sz,
};

pub trait NativeWeaponCapture {
    fn capture_iw5(
        &mut self,
        stream: &ZoneStream<'_>,
        strings: &ScriptStrings,
        fx_name_at_slot: &dyn Fn(Ptr) -> Option<String>,
    );
}

impl NativeWeaponCapture for WeaponCatalog {
    fn capture_iw5(
        &mut self,
        stream: &ZoneStream<'_>,
        strings: &ScriptStrings,
        fx_name_at_slot: &dyn Fn(Ptr) -> Option<String>,
    ) {
        let Some(geometry) = stream.weapon() else {
            return;
        };
        let Some(name) = geometry.name.and_then(|p| leftover_cstr_iw5(stream, p)) else {
            return;
        };
        let cstr = |p: Option<Ptr>| p.and_then(|ptr| leftover_cstr_iw5(stream, ptr));
        let ptr_id = |p: Ptr| AssetPointerIdentity {
            block: p.block,
            offset: p.offset,
        };
        let native = CapturedWeapon::capture(stream, strings, &geometry, fx_name_at_slot);
        let sounds = leftover_iw5_sounds(stream, strings, &geometry, &native);
        let mut sz_xanims = geometry
            .sz_xanims
            .map(|arr| read_sz_xanims_iw5(stream, arr))
            .unwrap_or([const { None }; WEAPON_ANIM_SLOTS]);
        apply_default_animations(&mut sz_xanims, &native.anim_overrides);
        let read_camo = |names: &[Option<Ptr>]| {
            let (mut models, mut invalid) = (Vec::new(), Vec::new());
            for (slot, ptr) in names.iter().enumerate().skip(1) {
                if let Some(ptr) = ptr {
                    match stream.cstr(*ptr) {
                        Ok(n) if !n.is_empty() => models.push((slot as u8, n.to_owned())),
                        _ => invalid.push(slot as u8),
                    }
                }
            }
            (models, invalid)
        };
        let (view, invalid_view) = read_camo(&geometry.gun_xmodel_names);
        let (world, invalid_world) = read_camo(&geometry.world_model_names);
        self.insert_capture(WeaponCaptureInput {
            namespace: crate::ID,
            impact_payload: None,
            alternate_weapon: cstr(geometry.alternate_weapon_name),
            reticle_center_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_RETICLE_CENTER_OFF,
                560,
            ),
            reticle_side_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_RETICLE_SIDE_OFF,
                568,
            ),
            name,
            weap_def: geometry.weap_def.map(ptr_id),
            display_name_key: cstr(geometry.display_name),
            reticle: leftover_iw5_reticle(stream, geometry.weap_def),
            hud_material_edges: WeaponHudMaterialEdges::default(),
            overlay_material: leftover_iw5_overlay_name(stream, &geometry),
            overlay_image: None,
            overlay_material_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_OVERLAY_SHADER_OFF,
                1352,
            ),
            attachment_assets: geometry.attachments.map(cstr).into(),
            attached_models: Default::default(),
            native_capture: WeaponNativeCapture::new(native),
            hud_icon: material_name(stream, geometry.weap_def, sz::WEAPON_DEF_HUD_ICON_OFF, 792),
            hud_icon_slot: asset_slot(stream, geometry.weap_def, sz::WEAPON_DEF_HUD_ICON_OFF, 792),
            pickup_icon: None,
            pickup_icon_slot: asset_slot(stream, geometry.weap_def, 508, 808),
            pickup_icon_image: None,
            pickup_icon_ratio: geometry
                .weap_def
                .map_or(0, |b| i32_at_iw5(stream, b, 512, 816)),
            hud_icon_ratio: geometry
                .weap_def
                .map_or(0, |b| i32_at_iw5(stream, b, 504, 800)),
            hud_icon_image: None,
            dpad_icon: None,
            dpad_icon_image: None,
            dpad_icon_atlas: None,
            dpad_icon_ratio: 0,
            kill_icon: geometry
                .kill_icon
                .and_then(|mat| xstring_at(stream, mat, 0, 0)),
            kill_icon_slot: geometry.kill_icon_slot.map(ptr_id),
            kill_icon_image: None,
            proj_trail: None,
            proj_trail_slot: None,
            proj_beacon: None,
            proj_beacon_slot: None,
            proj_ignition: None,
            proj_ignition_slot: None,
            projectile_fx: WeaponProjectileFx::default(),
            gun_xmodel: cstr(geometry.gun_xmodel_name),
            hand_xmodel: cstr(geometry.hand_xmodel_name),
            clip_model: None,
            world_model: cstr(geometry.world_model_name),
            camo_models: WeaponCamoModels {
                view,
                world,
                invalid_view,
                invalid_world,
                choices: Vec::new(),
            },
            skin_parent: None,
            projectile_model: cstr(geometry.projectile_model_name),
            rocket_model: cstr(geometry.rocket_model_name),
            knife_xmodel: cstr(geometry.knife_xmodel_name),
            world_knife_xmodel: None,
            turret_hints: [None, None],
            ai_script: None,
            ai_accuracy: Default::default(),
            sz_xanims,
            dual_wield_weapon: None,
            sz_xanims_right: [const { None }; WEAPON_ANIM_SLOTS],
            sz_xanims_left: [const { None }; WEAPON_ANIM_SLOTS],
            hide_tags: read_hide_tags_iw5(stream, strings, geometry.hide_tags),
            sounds,
            flame: None,
            combat_fx: read_iw5_combat_fx(stream, &geometry, fx_name_at_slot),
            combat_slots: WeaponCaptureFxSlots::default(),
            facts: capture_iw5_body_facts(stream, &geometry),
        });
    }
}

pub(super) fn leftover_cstr_iw5(stream: &ZoneStream<'_>, ptr: Ptr) -> Option<String> {
    stream
        .cstr(ptr)
        .ok()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn xstring_at(stream: &ZoneStream<'_>, row: Ptr, x86: usize, x64: usize) -> Option<String> {
    match stream.ptr_at(row, stream.layout(x86, x64)) {
        Ok(ZonePtr::Offset(q)) => leftover_cstr_iw5(stream, stream.resolve_alias(q)),
        _ => None,
    }
}

fn material_name(
    stream: &ZoneStream<'_>,
    weap_def: Option<Ptr>,
    x86: usize,
    x64: usize,
) -> Option<String> {
    let mat = match stream.ptr_at(weap_def?, stream.layout(x86, x64)).ok()? {
        ZonePtr::Offset(q) => stream.resolve_alias(q),
        _ => return None,
    };
    xstring_at(stream, mat, 0, 0)
}

fn asset_slot(
    stream: &ZoneStream<'_>,
    weap_def: Option<Ptr>,
    x86: usize,
    x64: usize,
) -> Option<AssetPointerIdentity> {
    let body = weap_def?;
    let field = stream.layout(x86, x64);
    match stream.ptr_at(body, field).ok()? {
        ZonePtr::Null => None,
        _ => {
            let cell = body.at(field);
            Some(AssetPointerIdentity {
                block: cell.block,
                offset: cell.offset,
            })
        }
    }
}

fn leftover_iw5_overlay_name(stream: &ZoneStream<'_>, geometry: &WeaponGeometry) -> Option<String> {
    geometry
        .overlay_material_names
        .iter()
        .flatten()
        .filter_map(|&p| leftover_cstr_iw5(stream, p))
        .find(|name| overlay_name_is_hud_iris(name))
        .or_else(|| {
            material_name(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_OVERLAY_SHADER_OFF,
                1352,
            )
        })
        .filter(|name| overlay_name_is_hud_iris(name))
}

fn leftover_iw5_reticle(stream: &ZoneStream<'_>, weap_def: Option<Ptr>) -> WeaponReticleAssets {
    WeaponReticleAssets {
        center_material: material_name(stream, weap_def, sz::WEAPON_DEF_RETICLE_CENTER_OFF, 560),
        side_material: material_name(stream, weap_def, sz::WEAPON_DEF_RETICLE_SIDE_OFF, 568),
        center_authored: asset_slot(stream, weap_def, sz::WEAPON_DEF_RETICLE_CENTER_OFF, 560)
            .is_some(),
        side_authored: asset_slot(stream, weap_def, sz::WEAPON_DEF_RETICLE_SIDE_OFF, 568).is_some(),
        center_size: weap_def.map_or(0, |b| {
            i32_at_iw5(stream, b, sz::WEAPON_DEF_RETICLE_CENTER_SIZE_OFF, 576)
        }),
        side_size: weap_def.map_or(0, |b| {
            i32_at_iw5(stream, b, sz::WEAPON_DEF_RETICLE_SIDE_SIZE_OFF, 580)
        }),
        ..WeaponReticleAssets::default()
    }
}

fn snd_alias(stream: &ZoneStream<'_>, body: Ptr, x86: usize, x64: usize) -> Option<String> {
    let wrapper = match stream.ptr_at(body, stream.layout(x86, x64)).ok()? {
        ZonePtr::Offset(q) => stream.resolve_alias(q),
        _ => return None,
    };
    let name_ptr = match stream.ptr_at(wrapper, 0).ok()? {
        ZonePtr::Offset(n) => stream.resolve_alias(n),
        _ => wrapper,
    };
    leftover_cstr_iw5(stream, name_ptr)
}

fn snd_ptr_kind(
    stream: &ZoneStream<'_>,
    body: Ptr,
    x86: usize,
    x64: usize,
) -> Option<&'static str> {
    Some(match stream.ptr_at(body, stream.layout(x86, x64)) {
        Ok(ZonePtr::Null) => "null",
        Ok(ZonePtr::Following) => "follow",
        Ok(ZonePtr::Insert) => "insert",
        Ok(ZonePtr::Offset(_)) => "offset",
        Err(_) => "err",
    })
}

fn leftover_iw5_sounds(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    geometry: &WeaponGeometry,
    native: &CapturedWeapon,
) -> WeaponSoundAliases {
    let Some(body) = geometry.weap_def else {
        return WeaponSoundAliases::default();
    };
    macro_rules! iw5_sounds {
        ({ $($field:ident => ($x86:expr, $x64:expr)),* $(,)? }, { $($rest:tt)* }) => {
            WeaponSoundAliases {
                $($field: snd_alias(stream, body, $x86, $x64),)*
                $($rest)*
                ..WeaponSoundAliases::default()
            }
        };
    }
    let mut sounds = iw5_sounds!({
        pickup => (sz::WEAPON_DEF_SND_PICKUP_OFF, 128),
        pickup_player => (sz::WEAPON_DEF_SND_PICKUP_PLAYER_OFF, 136),
        ammo_pickup => (sz::WEAPON_DEF_SND_AMMO_PICKUP_OFF, 144),
        ammo_pickup_player => (sz::WEAPON_DEF_SND_AMMO_PICKUP_PLAYER_OFF, 152),
        pullback => (sz::WEAPON_DEF_SND_PULLBACK_OFF, 168),
        pullback_player => (sz::WEAPON_DEF_SND_PULLBACK_PLAYER_OFF, 176),
        fire => (sz::WEAPON_DEF_SND_FIRE_OFF, 184),
        fire_player => (sz::WEAPON_DEF_SND_FIRE_PLAYER_OFF, 192),
        fire_player_akimbo => (sz::WEAPON_DEF_SND_FIRE_PLAYER_AKIMBO_OFF, 200),
        fire_loop => (sz::WEAPON_DEF_SND_FIRE_LOOP_OFF, 208),
        fire_loop_player => (sz::WEAPON_DEF_SND_FIRE_LOOP_PLAYER_OFF, 216),
        fire_stop => (sz::WEAPON_DEF_SND_FIRE_STOP_OFF, 224),
        fire_stop_player => (sz::WEAPON_DEF_SND_FIRE_STOP_PLAYER_OFF, 232),
        fire_last => (sz::WEAPON_DEF_SND_FIRE_LAST_OFF, 240),
        fire_last_player => (sz::WEAPON_DEF_SND_FIRE_LAST_PLAYER_OFF, 248),
        empty_fire => (sz::WEAPON_DEF_SND_EMPTY_FIRE_OFF, 256),
        empty_fire_player => (sz::WEAPON_DEF_SND_EMPTY_FIRE_PLAYER_OFF, 264),
        melee_swipe => (sz::WEAPON_DEF_SND_MELEE_SWIPE_OFF, 272),
        melee_swipe_player => (sz::WEAPON_DEF_SND_MELEE_SWIPE_PLAYER_OFF, 280),
        melee_hit => (sz::WEAPON_DEF_SND_MELEE_HIT_OFF, 288),
        melee_miss => (sz::WEAPON_DEF_SND_MELEE_MISS_OFF, 296),
        rechamber => (sz::WEAPON_DEF_SND_RECHAMBER_OFF, 304),
        rechamber_player => (sz::WEAPON_DEF_SND_RECHAMBER_PLAYER_OFF, 312),
        reload => (sz::WEAPON_DEF_SND_RELOAD_OFF, 320),
        reload_player => (sz::WEAPON_DEF_SND_RELOAD_PLAYER_OFF, 328),
        reload_empty => (sz::WEAPON_DEF_SND_RELOAD_EMPTY_OFF, 336),
        reload_empty_player => (sz::WEAPON_DEF_SND_RELOAD_EMPTY_PLAYER_OFF, 344),
        reload_start => (sz::WEAPON_DEF_SND_RELOAD_START_OFF, 352),
        reload_start_player => (sz::WEAPON_DEF_SND_RELOAD_START_PLAYER_OFF, 360),
        reload_end => (sz::WEAPON_DEF_SND_RELOAD_END_OFF, 368),
        reload_end_player => (sz::WEAPON_DEF_SND_RELOAD_END_PLAYER_OFF, 376),
        alt_switch => (sz::WEAPON_DEF_SND_ALT_SWITCH_OFF, 432),
        alt_switch_player => (sz::WEAPON_DEF_SND_ALT_SWITCH_PLAYER_OFF, 440),
        raise => (sz::WEAPON_DEF_SND_RAISE_OFF, 448),
        raise_player => (sz::WEAPON_DEF_SND_RAISE_PLAYER_OFF, 456),
        first_raise => (sz::WEAPON_DEF_SND_FIRST_RAISE_OFF, 464),
        first_raise_player => (sz::WEAPON_DEF_SND_FIRST_RAISE_PLAYER_OFF, 472),
        putaway => (sz::WEAPON_DEF_SND_PUTAWAY_OFF, 480),
        putaway_player => (sz::WEAPON_DEF_SND_PUTAWAY_PLAYER_OFF, 488),
        projectile => (96, 160),
    }, {
        notetrack_convention: NotetrackConvention::SoundMap,
        bounce: core::array::from_fn(|surface| {
            let ZonePtr::Offset(p) = stream.ptr_at(body, stream.layout(272, 512)).ok()? else { return None };
            let cell = surface * stream.pointer_bytes();
            snd_alias(stream, stream.resolve_alias(p), cell, cell)
        }),
        notetrack_sound_map: script_string_map(
            stream, strings, body,
            stream.layout(sz::WEAPON_DEF_NOTE_SOUND_KEYS_OFF, 48),
            stream.layout(sz::WEAPON_DEF_NOTE_SOUND_VALUES_OFF, 56),
            sz::WEAPON_DEF_NOTE_SOUND_MAP_COUNT,
        ),
        notetrack_rumble_map: script_string_map(
            stream, strings, body,
            stream.layout(sz::WEAPON_DEF_NOTE_RUMBLE_KEYS_OFF, 64),
            stream.layout(sz::WEAPON_DEF_NOTE_RUMBLE_VALUES_OFF, 72),
            sz::WEAPON_DEF_NOTE_RUMBLE_MAP_COUNT,
        ),
        dependency_aliases: native.sound_dependencies(),
        fire_ptr_kind: snd_ptr_kind(stream, body, sz::WEAPON_DEF_SND_FIRE_OFF, 184),
        fire_player_ptr_kind: snd_ptr_kind(stream, body, sz::WEAPON_DEF_SND_FIRE_PLAYER_OFF, 192),
        reload_player_ptr_kind: snd_ptr_kind(stream, body, sz::WEAPON_DEF_SND_RELOAD_PLAYER_OFF, 328),
    });
    apply_default_sounds(&mut sounds, &native.sound_overrides);
    sounds
}

fn read_iw5_combat_fx(
    stream: &ZoneStream<'_>,
    geometry: &WeaponGeometry,
    fx_name_at_slot: &dyn Fn(Ptr) -> Option<String>,
) -> WeaponCombatFx {
    let Some(body) = geometry.weap_def else {
        return WeaponCombatFx::empty(crate::ID);
    };
    let name = |x86, x64| match stream.ptr_at(body, stream.layout(x86, x64)) {
        Ok(ZonePtr::Offset(q)) => fx_name_at_slot(stream.resolve_alias(q)),
        _ => None,
    };
    let view_last_shot_eject_hint = name(sz::WEAPON_DEF_VIEW_LAST_SHOT_EJECT_OFF, 544);
    let world_last_shot_eject_hint = name(sz::WEAPON_DEF_WORLD_LAST_SHOT_EJECT_OFF, 552);
    WeaponCombatFx {
        view_flash_hint: name(sz::WEAPON_DEF_VIEW_FLASH_OFF, 112),
        world_flash_hint: name(sz::WEAPON_DEF_WORLD_FLASH_OFF, 120),
        view_shell_eject_hint: name(sz::WEAPON_DEF_VIEW_SHELL_EJECT_OFF, 528),
        world_shell_eject_hint: name(sz::WEAPON_DEF_WORLD_SHELL_EJECT_OFF, 536),
        last_shot_eject_pair_authored: view_last_shot_eject_hint.is_some()
            && world_last_shot_eject_hint.is_some(),
        view_last_shot_eject_hint,
        world_last_shot_eject_hint,
        ..WeaponCombatFx::empty(crate::ID)
    }
}

fn script_string_map(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    body: Ptr,
    keys_off: usize,
    values_off: usize,
    cap: usize,
) -> Vec<(String, String)> {
    ScriptStringMap::at(stream, body, keys_off, values_off)
        .map(|map| iw5_script_string_pairs(stream, strings, map, cap))
        .unwrap_or_default()
}

pub(super) fn iw5_script_string_pairs(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    map: ScriptStringMap,
    cap: usize,
) -> Vec<(String, String)> {
    map.pairs(stream, cap)
        .filter_map(|(key_id, val_id)| {
            let key = strings.get(stream, key_id).filter(|s| !s.is_empty())?;
            let val = strings
                .get(stream, val_id)
                .filter(|s| !s.is_empty())
                .unwrap_or(key);
            Some((key.to_owned(), val.to_owned()))
        })
        .collect()
}

fn read_hide_tags_iw5(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    arr: Option<Ptr>,
) -> Vec<String> {
    let Some(arr) = arr else { return Vec::new() };
    (0..32usize)
        .map_while(|i| stream.u16_at(arr, i * 2).ok())
        .filter(|&id| id != 0)
        .filter_map(|id| {
            strings
                .get(stream, id)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect()
}
