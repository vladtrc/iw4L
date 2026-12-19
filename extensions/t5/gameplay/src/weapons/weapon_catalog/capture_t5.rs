use super::*;
use asset_material::AssetPointerIdentity;
use ext_t5_fastfile::{Ptr, ScriptStrings, WeaponGeometry, ZonePtr, ZoneStream, size as sz};

pub trait NativeWeaponCapture {
    fn capture_t5(&mut self, stream: &ZoneStream<'_>, strings: &ScriptStrings);
}

macro_rules! read_t5_fields {
    ($stream:expr, $body:expr, $target:expr;
        $(i32 { $($ifield:ident => $ioff:expr),* $(,)? })?
        $(f32 { $($ffield:ident => $foff:expr),* $(,)? })?
        $(bool { $($bfield:ident => $boff:expr),* $(,)? })?
    ) => {
        $($($target.$ifield = i32_at($stream, $body, $ioff);)*)?
        $($($target.$ffield = f32_at($stream, $body, $foff);)*)?
        $($($target.$bfield = u8_at($stream, $body, $boff) != 0;)*)?
    };
}

impl NativeWeaponCapture for WeaponCatalog {
    fn capture_t5(&mut self, stream: &ZoneStream<'_>, strings: &ScriptStrings) {
        let Some(geometry) = stream.weapon() else {
            return;
        };
        let cstr = |p: Option<Ptr>| {
            p.and_then(|ptr| stream.cstr(ptr).ok())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        let Some(name) = cstr(geometry.name) else {
            return;
        };
        let def_cstr = |off| geometry.weap_def.and_then(|b| cstr_at(stream, b, off));
        let (overlay_material, overlay_material_slot) =
            overlay_pick(stream, &geometry).unwrap_or((None, None));
        let mut reticle = capture_reticle(stream, geometry.weap_def);
        reticle.center_material = geometry
            .reticle_center_name
            .and_then(|p| stream.cstr(p).ok())
            .map(str::to_owned)
            .or(reticle.center_material);
        reticle.side_material = geometry
            .reticle_side_name
            .and_then(|p| stream.cstr(p).ok())
            .map(str::to_owned)
            .or(reticle.side_material);
        let (combat_fx, combat_slots) = capture_combat_fx(stream, &geometry);
        let mut captured = WeaponCaptureInput {
            namespace: crate::ID,
            impact_payload: def_cstr(sz::WEAPON_DEF_IMPACT_PAYLOAD_OFF),
            alternate_weapon: cstr(geometry.alternate_weapon_name),
            reticle_center_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_RETICLE_CENTER_OFF,
            ),
            reticle_side_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_RETICLE_SIDE_OFF,
            ),
            name,
            weap_def: geometry.weap_def.map(ptr_id),
            display_name_key: cstr(geometry.display_name),
            reticle,
            hud_material_edges: WeaponHudMaterialEdges::default(),
            overlay_material,
            overlay_image: None,
            overlay_material_slot,
            attachment_assets: Vec::new(),
            attached_models: Default::default(),
            native_capture: Default::default(),
            hud_icon: geometry
                .weap_def
                .and_then(|b| material_name(stream, b, sz::WEAPON_DEF_HUD_ICON_OFF)),
            hud_icon_slot: asset_slot(stream, geometry.weap_def, sz::WEAPON_DEF_HUD_ICON_OFF),
            pickup_icon: None,
            pickup_icon_slot: None,
            pickup_icon_image: None,
            pickup_icon_ratio: 0,
            hud_icon_ratio: geometry.weap_def.map_or(0, |b| i32_at(stream, b, 0x324)),
            hud_icon_image: None,
            dpad_icon: None,
            dpad_icon_image: None,
            dpad_icon_atlas: None,
            dpad_icon_ratio: 0,
            kill_icon: geometry
                .kill_icon_name
                .and_then(|ptr| stream.cstr(ptr).ok())
                .map(asset_core::AssetRef::bare_name)
                .filter(|n| !n.is_empty())
                .map(str::to_owned),
            kill_icon_slot: asset_slot(stream, geometry.weap_def, sz::WEAPON_DEF_KILL_ICON_OFF),
            kill_icon_image: None,
            proj_trail: None,
            proj_trail_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_PROJ_TRAIL_EFFECT_OFF,
            ),
            proj_beacon: None,
            proj_beacon_slot: None,
            proj_ignition: None,
            proj_ignition_slot: asset_slot(
                stream,
                geometry.weap_def,
                sz::WEAPON_DEF_PROJ_IGNITION_EFFECT_OFF,
            ),
            projectile_fx: WeaponProjectileFx::default(),
            gun_xmodel: cstr(geometry.gun_xmodel_name),
            hand_xmodel: cstr(geometry.hand_xmodel_name),
            camo_models: WeaponCamoModels::default(),
            skin_parent: def_cstr(sz::WEAPON_DEF_PARENT_WEAPON_NAME_OFF),
            clip_model: None,
            world_model: cstr(geometry.world_model_name),
            projectile_model: cstr(geometry.projectile_model_name),
            knife_xmodel: None,
            turret_hints: [None, None],
            ai_script: None,
            world_knife_xmodel: None,
            rocket_model: cstr(geometry.rocket_model_name),
            sz_xanims: geometry
                .sz_xanims
                .map(|arr| read_sz_xanims(stream, arr, false))
                .unwrap_or([const { None }; WEAPON_ANIM_SLOTS]),
            dual_wield_weapon: def_cstr(sz::WEAPON_DEF_DUAL_WIELD_WEAPON_NAME_OFF),
            sz_xanims_right: [const { None }; WEAPON_ANIM_SLOTS],
            sz_xanims_left: geometry
                .sz_xanims
                .map(|arr| read_sz_xanims(stream, arr, true))
                .unwrap_or([const { None }; WEAPON_ANIM_SLOTS]),
            hide_tags: read_hide_tags(stream, strings, geometry.hide_tags),
            sounds: capture_sounds(stream, strings, &geometry),
            ai_accuracy: Default::default(),
            combat_fx,
            flame: crate::weapons::flame_stream::capture(stream, &geometry),
            combat_slots,
            facts: capture_body_facts(stream, &geometry),
        };
        let lower = captured.name.to_ascii_lowercase();
        if lower.strip_suffix("_mp").unwrap_or(&lower) == "hatchet" {
            captured.facts.weap_class = 9;
            captured.facts.stick_to_players = true;
        }
        self.insert_capture(captured);
    }
}

fn ptr_id(p: Ptr) -> AssetPointerIdentity {
    AssetPointerIdentity {
        block: p.block,
        offset: p.offset,
    }
}
fn i32_at(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> i32 {
    stream.i32_at(body, off).unwrap_or(0)
}
fn u8_at(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> u8 {
    stream.u8_at(body, off).unwrap_or(0)
}
fn f32_at(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> f32 {
    stream.f32_at(body, off).unwrap_or(0.0)
}
fn offset_ptr(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> Option<Ptr> {
    match stream.ptr_at(body, off).ok()? {
        ZonePtr::Offset(q) => Some(stream.resolve_alias(q)),
        _ => None,
    }
}
fn cstr_at(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> Option<String> {
    stream
        .cstr(offset_ptr(stream, body, off)?)
        .ok()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}
fn material_name(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> Option<String> {
    cstr_at(stream, offset_ptr(stream, body, off)?, 0)
}
fn asset_slot(
    stream: &ZoneStream<'_>,
    body: Option<Ptr>,
    off: usize,
) -> Option<AssetPointerIdentity> {
    let body = body?;
    match stream.ptr_at(body, off).ok()? {
        ZonePtr::Null => None,
        _ => Some(ptr_id(body.at(off))),
    }
}

fn remap_t5_weap_class(raw: i32) -> i32 {
    match raw {
        0 => 0,
        1..=7 => raw + 1,
        8 => 10,
        10 => 11,
        other => other,
    }
}

fn read_sz_xanims(
    stream: &ZoneStream<'_>,
    arr: Ptr,
    left: bool,
) -> [Option<String>; WEAPON_ANIM_SLOTS] {
    use sz::weap_anim as a;
    let t5: [Option<String>; sz::WEAPON_XANIM_COUNT] =
        core::array::from_fn(|i| cstr_at(stream, arr, i * 4));
    macro_rules! anim_map {
        ($($name:ident),* $(,)?) => { [$( (a::$name, weap_anim::$name) ),*] };
    }
    let mut out = [const { None }; WEAPON_ANIM_SLOTS];
    let shared = anim_map!(
        IDLE,
        EMPTY_IDLE,
        FIRE,
        HOLD_FIRE,
        LASTSHOT,
        RECHAMBER,
        MELEE,
        MELEE_CHARGE,
        RELOAD,
        RELOAD_EMPTY,
        RELOAD_START,
        RELOAD_END,
        RAISE,
        FIRST_RAISE,
        DROP,
        ALT_RAISE,
        ALT_DROP,
        QUICK_RAISE,
        QUICK_DROP,
        EMPTY_RAISE,
        EMPTY_DROP,
        SPRINT_IN,
        SPRINT_LOOP,
        SPRINT_OUT,
        DETONATE,
        NIGHTVISION_WEAR,
        NIGHTVISION_REMOVE,
        ADS_FIRE,
        ADS_LASTSHOT,
        ADS_RECHAMBER,
        ADS_UP,
        ADS_DOWN
    );
    let extra = [
        (a::RELOAD_QUICK, weap_anim_extra::RELOAD_QUICK),
        (a::RELOAD_QUICK_EMPTY, weap_anim_extra::RELOAD_QUICK_EMPTY),
    ];
    for (src, dst) in shared.into_iter().chain(extra) {
        if src < t5.len() {
            out[dst] = t5[src].clone();
        }
    }
    if left {
        for (src, dst) in [
            (a::IDLE_LEFT, weap_anim::IDLE),
            (a::EMPTY_IDLE_LEFT, weap_anim::EMPTY_IDLE),
            (a::FIRE_LEFT, weap_anim::FIRE),
            (a::LASTSHOT_LEFT, weap_anim::LASTSHOT),
            (a::RELOAD_LEFT, weap_anim::RELOAD),
            (a::RELOAD_EMPTY_LEFT, weap_anim::RELOAD_EMPTY),
        ] {
            out[dst] = t5[src].clone();
        }
    }
    out
}

fn read_bounce_array(stream: &ZoneStream<'_>, body: Ptr, off: usize) -> Option<[f32; 31]> {
    let arr = offset_ptr(stream, body, off)?;
    let mut values = [0.0; 31];
    for (i, value) in values.iter_mut().enumerate() {
        *value = stream.f32_at(arr, i * 4).ok()?;
    }
    Some(values)
}

fn ads_rate(trans_ms: i32, stored: f32) -> f32 {
    if stored > 0.0 {
        stored
    } else if trans_ms > 0 {
        1.0 / trans_ms as f32
    } else {
        0.0
    }
}

fn apply_t5_flame(stream: &ZoneStream<'_>, body: Ptr, facts: &mut WeaponBodyFacts) {
    let fuel_tank = u8_at(stream, body, sz::WEAPON_DEF_FUEL_TANK_WEAPON_OFF) != 0;
    let tank_life_ms = i32_at(stream, body, sz::WEAPON_DEF_TANK_LIFE_TIME_OFF);
    if fuel_tank && tank_life_ms > 0 && facts.fire_time_ms > 0 {
        let ticks = (tank_life_ms / facts.fire_time_ms).max(1);
        facts.clip_size = facts.clip_size.saturating_mul(ticks);
        if !facts.ammo_count_clip_relative {
            facts.start_ammo = facts.start_ammo.saturating_mul(ticks);
            facts.max_ammo = facts.max_ammo.saturating_mul(ticks);
        }
    }
    facts.flame_damage_interval_ms =
        f32_at(stream, body, sz::WEAPON_DEF_DAMAGE_INTERVAL_OFF) as i32;
    let reach =
        offset_ptr(stream, body, sz::WEAPON_DEF_FLAME_TABLE_FIRST_PERSON_OFF).map_or(0.0, |t| {
            f32_at(stream, t, sz::FLAME_TABLE_STREAM_FUEL_LENGTH_OFF)
                + f32_at(stream, t, sz::FLAME_TABLE_STREAM_FLAME_LENGTH_OFF)
        });
    facts.min_damage = facts.damage;
    facts.max_damage_range = reach;
    facts.min_damage_range = reach;
}

fn capture_reticle(stream: &ZoneStream<'_>, weap_def: Option<Ptr>) -> WeaponReticleAssets {
    WeaponReticleAssets {
        center_material: weap_def
            .and_then(|b| material_name(stream, b, sz::WEAPON_DEF_RETICLE_CENTER_OFF)),
        side_material: weap_def
            .and_then(|b| material_name(stream, b, sz::WEAPON_DEF_RETICLE_SIDE_OFF)),
        center_authored: asset_slot(stream, weap_def, sz::WEAPON_DEF_RETICLE_CENTER_OFF).is_some(),
        side_authored: asset_slot(stream, weap_def, sz::WEAPON_DEF_RETICLE_SIDE_OFF).is_some(),
        center_size: weap_def.map_or(0, |b| {
            i32_at(stream, b, sz::WEAPON_DEF_RETICLE_CENTER_SIZE_OFF)
        }),
        side_size: weap_def.map_or(0, |b| {
            i32_at(stream, b, sz::WEAPON_DEF_RETICLE_SIDE_SIZE_OFF)
        }),
        ..WeaponReticleAssets::default()
    }
}

fn overlay_pick(
    stream: &ZoneStream<'_>,
    geometry: &WeaponGeometry,
) -> Option<(Option<String>, Option<AssetPointerIdentity>)> {
    let variant = geometry.variant?;
    let pick = |name_ptr: Option<Ptr>, off| {
        let name = name_ptr
            .and_then(|p| stream.cstr(p).ok())
            .map(str::to_owned)
            .or_else(|| material_name(stream, variant, off));
        (name, asset_slot(stream, Some(variant), off))
    };
    let (hi, hi_slot) = pick(
        geometry.overlay_material_name,
        sz::WEAPON_VARIANT_OVERLAY_SHADER_OFF,
    );
    let (lo, lo_slot) = pick(
        geometry.overlay_material_lowres_name,
        sz::WEAPON_VARIANT_OVERLAY_SHADER_LOWRES_OFF,
    );
    if hi.as_deref().is_some_and(overlay_name_is_hud_iris) {
        Some((hi, hi_slot))
    } else if lo.as_deref().is_some_and(overlay_name_is_hud_iris) {
        Some((lo, lo_slot))
    } else {
        Some((hi.or(lo), hi_slot.or(lo_slot)))
    }
}

fn capture_combat_fx(
    stream: &ZoneStream<'_>,
    geometry: &WeaponGeometry,
) -> (WeaponCombatFx, WeaponCaptureFxSlots) {
    let body = geometry.weap_def;
    let slot = |off| asset_slot(stream, body, off);
    let hint = |off| body.and_then(|b| material_name(stream, b, off));
    let slots = WeaponCaptureFxSlots {
        view_flash: slot(sz::WEAPON_DEF_VIEW_FLASH_OFF),
        world_flash: slot(sz::WEAPON_DEF_WORLD_FLASH_OFF),
        view_shell_eject: slot(sz::WEAPON_DEF_VIEW_SHELL_EJECT_OFF),
        world_shell_eject: slot(sz::WEAPON_DEF_WORLD_SHELL_EJECT_OFF),
        view_last_shot_eject: slot(sz::WEAPON_DEF_VIEW_LAST_SHOT_EJECT_OFF),
        world_last_shot_eject: slot(sz::WEAPON_DEF_WORLD_LAST_SHOT_EJECT_OFF),
        explosion: slot(sz::WEAPON_DEF_PROJ_EXPLOSION_EFFECT_OFF),
        tracer: None,
    };
    let fx = WeaponCombatFx {
        view_flash_hint: hint(sz::WEAPON_DEF_VIEW_FLASH_OFF),
        world_flash_hint: hint(sz::WEAPON_DEF_WORLD_FLASH_OFF),
        view_shell_eject_hint: hint(sz::WEAPON_DEF_VIEW_SHELL_EJECT_OFF),
        world_shell_eject_hint: hint(sz::WEAPON_DEF_WORLD_SHELL_EJECT_OFF),
        view_last_shot_eject_hint: hint(sz::WEAPON_DEF_VIEW_LAST_SHOT_EJECT_OFF),
        world_last_shot_eject_hint: hint(sz::WEAPON_DEF_WORLD_LAST_SHOT_EJECT_OFF),
        explosion_hint: hint(sz::WEAPON_DEF_PROJ_EXPLOSION_EFFECT_OFF),
        last_shot_eject_pair_authored: slots.view_last_shot_eject.is_some()
            && slots.world_last_shot_eject.is_some(),
        ..WeaponCombatFx::empty(crate::ID)
    };
    (fx, slots)
}

fn capture_sounds(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    geometry: &WeaponGeometry,
) -> WeaponSoundAliases {
    let Some(body) = geometry.weap_def else {
        return WeaponSoundAliases::default();
    };
    let gas = geometry.weap_type == weapon_iw4::WEAPTYPE_GAS;
    let flame_sound = |table_off, sound_off| {
        let table = gas.then(|| offset_ptr(stream, body, table_off))??;
        cstr_at(stream, table, sound_off)
    };
    macro_rules! t5_sounds {
        ({ $($field:ident => $off:expr),* $(,)? }, { $($rest:tt)* }) => {
            WeaponSoundAliases {
                $($field: cstr_at(stream, body, $off),)*
                $($rest)*
                ..WeaponSoundAliases::default()
            }
        };
    }
    t5_sounds!({
        pickup => sz::WEAPON_DEF_SND_PICKUP_OFF,
        pickup_player => sz::WEAPON_DEF_SND_PICKUP_PLAYER_OFF,
        ammo_pickup => sz::WEAPON_DEF_SND_AMMO_PICKUP_OFF,
        ammo_pickup_player => sz::WEAPON_DEF_SND_AMMO_PICKUP_PLAYER_OFF,
        projectile => sz::WEAPON_DEF_PROJECTILE_SOUND_OFF,
        pullback => sz::WEAPON_DEF_SND_PULLBACK_OFF,
        pullback_player => sz::WEAPON_DEF_SND_PULLBACK_PLAYER_OFF,
        proj_explosion => sz::WEAPON_DEF_PROJ_EXPLOSION_SOUND_OFF,
        proj_ignition_sound => sz::WEAPON_DEF_PROJ_IGNITION_SOUND_OFF,
        fire => sz::WEAPON_DEF_SND_FIRE_OFF,
        fire_player => sz::WEAPON_DEF_SND_FIRE_PLAYER_OFF,
        empty_fire => sz::WEAPON_DEF_SND_EMPTY_FIRE_OFF,
        empty_fire_player => sz::WEAPON_DEF_SND_EMPTY_FIRE_PLAYER_OFF,
        rechamber => sz::WEAPON_DEF_SND_RECHAMBER_OFF,
        rechamber_player => sz::WEAPON_DEF_SND_RECHAMBER_PLAYER_OFF,
        reload => sz::WEAPON_DEF_SND_RELOAD_OFF,
        reload_player => sz::WEAPON_DEF_SND_RELOAD_PLAYER_OFF,
        reload_empty => sz::WEAPON_DEF_SND_RELOAD_EMPTY_OFF,
        reload_empty_player => sz::WEAPON_DEF_SND_RELOAD_EMPTY_PLAYER_OFF,
        reload_start => sz::WEAPON_DEF_SND_RELOAD_START_OFF,
        reload_start_player => sz::WEAPON_DEF_SND_RELOAD_START_PLAYER_OFF,
        reload_end => sz::WEAPON_DEF_SND_RELOAD_END_OFF,
        reload_end_player => sz::WEAPON_DEF_SND_RELOAD_END_PLAYER_OFF,
        alt_switch => sz::WEAPON_DEF_SND_ALT_SWITCH_OFF,
        alt_switch_player => sz::WEAPON_DEF_SND_ALT_SWITCH_PLAYER_OFF,
        raise_player => sz::WEAPON_DEF_SND_RAISE_PLAYER_OFF,
        putaway_player => sz::WEAPON_DEF_SND_PUTAWAY_PLAYER_OFF,
        melee_swipe => sz::WEAPON_DEF_SND_MELEE_SWIPE_OFF,
        melee_swipe_player => sz::WEAPON_DEF_SND_MELEE_SWIPE_PLAYER_OFF,
        melee_hit => sz::WEAPON_DEF_SND_MELEE_HIT_OFF,
        melee_miss => sz::WEAPON_DEF_SND_MELEE_MISS_OFF,
    }, {
        notetrack_convention: NotetrackConvention::InlinePrefix,
        bounce: core::array::from_fn(|surface| {
            cstr_at(stream, offset_ptr(stream, body, sz::WEAPON_DEF_BOUNCE_SOUND_OFF)?, surface * 4)
        }),
        fire_start: flame_sound(sz::WEAPON_DEF_FLAME_TABLE_THIRD_PERSON_OFF, sz::FLAME_TABLE_IGNITE_SOUND_OFF),
        fire_start_player: flame_sound(sz::WEAPON_DEF_FLAME_TABLE_FIRST_PERSON_OFF, sz::FLAME_TABLE_IGNITE_SOUND_OFF),
        fire_loop: flame_sound(sz::WEAPON_DEF_FLAME_TABLE_THIRD_PERSON_OFF, sz::FLAME_TABLE_ON_LOOP_SOUND_OFF),
        fire_loop_player: flame_sound(sz::WEAPON_DEF_FLAME_TABLE_FIRST_PERSON_OFF, sz::FLAME_TABLE_ON_LOOP_SOUND_OFF),
        fire_stop: flame_sound(sz::WEAPON_DEF_FLAME_TABLE_THIRD_PERSON_OFF, sz::FLAME_TABLE_COOLDOWN_SOUND_OFF),
        fire_stop_player: flame_sound(sz::WEAPON_DEF_FLAME_TABLE_FIRST_PERSON_OFF, sz::FLAME_TABLE_COOLDOWN_SOUND_OFF),
        notetrack_sound_map: read_script_string_map(
            stream, strings, body, sz::WEAPON_DEF_NOTE_SOUND_KEYS_OFF, sz::WEAPON_DEF_NOTE_SOUND_VALUES_OFF,
        ),
    })
}

fn read_script_string_map(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    body: Ptr,
    keys_off: usize,
    values_off: usize,
) -> Vec<(String, String)> {
    let (Some(keys), Some(values)) = (
        offset_ptr(stream, body, keys_off),
        offset_ptr(stream, body, values_off),
    ) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for i in 0..sz::WEAPON_NOTETRACK_COUNT {
        let Ok(key_id) = stream.u16_at(keys, i * 2) else {
            break;
        };
        if key_id == 0 {
            break;
        }
        let Ok(val_id) = stream.u16_at(values, i * 2) else {
            break;
        };
        if let (Some(k), Some(v)) = (
            strings.get(stream, key_id).filter(|s| !s.is_empty()),
            strings.get(stream, val_id).filter(|s| !s.is_empty()),
        ) {
            out.push((k.to_owned(), v.to_owned()));
        }
    }
    out
}

fn capture_body_facts(stream: &ZoneStream<'_>, geometry: &WeaponGeometry) -> WeaponBodyFacts {
    let mut facts = WeaponBodyFacts {
        body_resolved: geometry.weap_def.is_some(),
        fire_time_ms: geometry.fire_time_ms,
        clip_size: geometry.clip_size,
        weap_type: geometry.weap_type,
        weap_class: remap_t5_weap_class(geometry.weap_class),
        fire_type: geometry.fire_type,
        move_speed_scale: geometry.move_speed_scale,
        ads_move_speed_scale: geometry.ads_move_speed_scale,
        rechamber_time_ms: geometry.rechamber_time_ms,
        drop_time_ms: geometry.drop_time_ms,
        alternate_raise_time_ms: geometry.alternate_raise_time_ms,
        alternate_drop_time_ms: geometry.alternate_drop_time_ms,
        raise_time_ms: geometry.raise_time_ms,
        bolt_action: geometry.bolt_action,
        select_requires_ammo: Some(false),
        ..WeaponBodyFacts::default()
    };
    if let Some(body) = geometry.weap_def {
        facts.kill_icon_ratio = i32_at(stream, body, sz::WEAPON_DEF_KILL_ICON_RATIO_OFF);
        facts.flip_kill_icon = u8_at(stream, body, sz::WEAPON_DEF_FLIP_KILL_ICON_OFF) != 0;
    }
    if let Some(variant) = geometry.variant {
        facts.silenced = u8_at(stream, variant, sz::WEAPON_VARIANT_SILENCED_OFF) != 0;
        if u8_at(stream, variant, sz::WEAPON_VARIANT_RAPID_FIRE_OFF) != 0 {
            facts.fire_time_ms = (facts.fire_time_ms as f32 * 0.75) as i32;
        }
        facts.reload_time_ms = i32_at(stream, variant, sz::WEAPON_VARIANT_RELOAD_TIME_OFF);
        facts.reload_empty_time_ms =
            i32_at(stream, variant, sz::WEAPON_VARIANT_RELOAD_EMPTY_TIME_OFF);
        facts.ads_in_rate = ads_rate(
            i32_at(stream, variant, sz::WEAPON_VARIANT_ADS_TRANS_IN_OFF),
            f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_IN_RATE_OFF),
        );
        facts.ads_out_rate = ads_rate(
            i32_at(stream, variant, sz::WEAPON_VARIANT_ADS_TRANS_OUT_OFF),
            f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_OUT_RATE_OFF),
        );
        let fovs = [
            f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_ZOOM_FOV3_OFF),
            f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_ZOOM_FOV2_OFF),
            f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_ZOOM_FOV1_OFF),
        ];
        facts.ads_zoom_fov = fovs
            .into_iter()
            .find(|&f| f.is_finite() && f > 0.0 && f < 180.0)
            .unwrap_or(0.0);
        if geometry
            .name
            .and_then(|p| stream.cstr(p).ok())
            .is_some_and(|name| name.split('_').any(|part| part == "vzoom"))
        {
            facts.scope_zoom =
                weapon_iw4::ScopeZoom::from_fovs([facts.ads_zoom_fov, fovs[1], fovs[2]]);
        }
        facts.ads_zoom_in_frac = f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_ZOOM_IN_FRAC_OFF);
        facts.ads_zoom_out_frac = f32_at(stream, variant, sz::WEAPON_VARIANT_ADS_ZOOM_OUT_FRAC_OFF);
    }
    let Some(body) = geometry.weap_def else {
        return facts;
    };
    read_t5_fields!(stream, body, facts;
        i32 {
            inventory_type => sz::WEAPON_INVENTORY_TYPE_OFF,
            impact_type => sz::WEAPON_DEF_IMPACT_TYPE_OFF,
            ammo_counter_clip => sz::WEAPON_DEF_AMMO_COUNTER_CLIP_OFF,
            start_ammo => sz::WEAPON_DEF_START_AMMO_OFF,
            max_ammo => sz::WEAPON_DEF_MAX_AMMO_OFF,
            shots_per_fire => sz::WEAPON_DEF_SHOT_COUNT_OFF,
            damage => sz::WEAPON_DEF_DAMAGE_OFF,
            min_damage => sz::WEAPON_DEF_MIN_DAMAGE_OFF,
            explosion_radius => sz::WEAPON_DEF_EXPLOSION_RADIUS_OFF,
            explosion_radius_min => sz::WEAPON_DEF_EXPLOSION_RADIUS_MIN_OFF,
            explosion_inner_damage => sz::WEAPON_DEF_EXPLOSION_INNER_DAMAGE_OFF,
            explosion_outer_damage => sz::WEAPON_DEF_EXPLOSION_OUTER_DAMAGE_OFF,
            projectile_speed => sz::WEAPON_DEF_PROJECTILE_SPEED_OFF,
            projectile_speed_up => sz::WEAPON_DEF_PROJECTILE_SPEED_UP_OFF,
            projectile_activate_dist => sz::WEAPON_DEF_PROJECTILE_ACTIVATE_DIST_OFF,
            projectile_explosion_type => sz::WEAPON_DEF_PROJ_EXPLOSION_TYPE_OFF,
            missile_guidance => sz::WEAPON_DEF_MISSILE_GUIDANCE_OFF,
            ignition_delay_ms => sz::WEAPON_DEF_IGNITION_DELAY_OFF,
            hold_fire_time_ms => sz::WEAPON_DEF_HOLD_FIRE_TIME_OFF,
            fuse_time_ms => sz::WEAPON_DEF_FUSE_TIME_OFF,
            stickiness => sz::WEAPON_DEF_STICKINESS_OFF,
            fire_delay_ms => sz::WEAPON_DEF_FIRE_DELAY_OFF,
            quick_drop_time_ms => sz::WEAPON_QUICK_DROP_TIME_OFF,
            quick_raise_time_ms => sz::WEAPON_QUICK_RAISE_TIME_OFF,
            first_raise_time_ms => sz::WEAPON_FIRST_RAISE_TIME_OFF,
            melee_damage => sz::WEAPON_DEF_MELEE_DAMAGE_OFF,
            melee_time_ms => sz::WEAPON_DEF_MELEE_TIME_OFF,
            melee_delay_ms => sz::WEAPON_DEF_MELEE_DELAY_OFF,
            melee_charge_time_ms => sz::WEAPON_DEF_MELEE_CHARGE_TIME_OFF,
            melee_charge_delay_ms => sz::WEAPON_DEF_MELEE_CHARGE_DELAY_OFF,
            rechamber_bolt_delay_ms => sz::WEAPON_DEF_RECHAMBER_BOLT_TIME_OFF,
            reload_show_rocket_time_ms => 0x3d4,
            reload_add_time_ms => sz::WEAPON_DEF_RELOAD_ADD_TIME_OFF,
            reload_empty_add_time_ms => sz::WEAPON_DEF_RELOAD_EMPTY_ADD_TIME_OFF,
            reload_start_time_ms => sz::WEAPON_DEF_RELOAD_START_TIME_OFF,
            reload_start_add_time_ms => sz::WEAPON_DEF_RELOAD_START_ADD_TIME_OFF,
            reload_end_time_ms => sz::WEAPON_DEF_RELOAD_END_TIME_OFF,
            reload_ammo_add => sz::WEAPON_DEF_RELOAD_AMMO_ADD_OFF,
            reload_start_add => sz::WEAPON_DEF_RELOAD_START_ADD_OFF,
            overlay_reticle => sz::WEAPON_DEF_ADS_OVERLAY_RETICLE_OFF,
            overlay_interface => sz::WEAPON_DEF_ADS_OVERLAY_INTERFACE_OFF,
            i_reticle_side_size => sz::WEAPON_DEF_RETICLE_SIDE_SIZE_OFF,
            i_reticle_min_ofs => sz::WEAPON_DEF_RETICLE_MIN_OFS_OFF,
        }
        f32 {
            max_damage_range => sz::WEAPON_DEF_MAX_DAMAGE_RANGE_OFF,
            min_damage_range => sz::WEAPON_DEF_MIN_DAMAGE_RANGE_OFF,
            ads_overlay_width => sz::WEAPON_DEF_ADS_OVERLAY_WIDTH_OFF,
            ads_overlay_height => sz::WEAPON_DEF_ADS_OVERLAY_HEIGHT_OFF,
            hip_reticle_side_pos => sz::WEAPON_DEF_HIP_RETICLE_SIDE_POS_OFF,
        }
        bool {
            dual_wield => sz::WEAPON_DEF_DUAL_WIELD_OFF,
            ammo_count_clip_relative => sz::WEAPON_DEF_AMMO_COUNT_CLIP_RELATIVE_OFF,
            proj_impact_explode => sz::WEAPON_DEF_PROJ_IMPACT_EXPLODE_OFF,
            require_lock_to_fire => sz::WEAPON_DEF_REQUIRE_LOCK_TO_FIRE_OFF,
            has_detonator => sz::WEAPON_DEF_HAS_DETONATOR_OFF,
            timed_detonation => sz::WEAPON_DEF_TIMED_DETONATION_OFF,
            projectile_rotates => sz::WEAPON_DEF_ROTATE_OFF,
            cook_off_hold => sz::WEAPON_DEF_COOK_OFF_HOLD_OFF,
            use_as_melee => sz::WEAPON_DEF_USE_AS_MELEE_OFF,
            no_ads_when_mag_empty => sz::WEAPON_DEF_NO_ADS_WHEN_MAG_EMPTY_OFF,
            aim_down_sight => sz::WEAPON_DEF_AIM_DOWN_SIGHT_OFF,
            rechamber_while_ads => sz::WEAPON_DEF_RECHAMBER_WHILE_ADS_OFF,
            ads_fire_only => sz::WEAPON_DEF_ADS_FIRE_ONLY_OFF,
            no_partial_reload => sz::WEAPON_DEF_NO_PARTIAL_RELOAD_OFF,
            segmented_reload => sz::WEAPON_DEF_SEGMENTED_RELOAD_OFF,
        }
    );
    facts.apply_hip_spread(core::array::from_fn(|i| {
        f32_at(
            stream,
            body,
            sz::WEAPON_DEF_HIP_SPREAD_STAND_MIN_OFF + i * 4,
        )
    }));
    facts.offhand_class = match i32_at(stream, body, sz::WEAPON_DEF_OFFHAND_CLASS_OFF) {
        4 => 5,
        other => other,
    };
    facts.stick_to_players = matches!(facts.stickiness, 1 | 5);
    facts.offhand_hold_is_cancelable =
        Some(u8_at(stream, body, sz::WEAPON_DEF_OFFHAND_HOLD_IS_CANCELABLE_OFF) != 0);
    facts.parallel_bounce = read_bounce_array(stream, body, sz::WEAPON_DEF_PARALLEL_BOUNCE_OFF);
    facts.perpendicular_bounce =
        read_bounce_array(stream, body, sz::WEAPON_DEF_PERPENDICULAR_BOUNCE_OFF);
    // T5 shares IW4's hit locations through GUN; IW4's final SHIELD slot
    // has no corresponding authored T5 damage multiplier.
    facts.location_damage_mult =
        offset_ptr(stream, body, sz::WEAPON_DEF_LOCATION_DAMAGE_MULTIPLIERS_OFF).and_then(|ptr| {
            let mut multipliers = [0.0; weapon_iw4::HITLOC_COUNT];
            for (index, value) in multipliers
                .iter_mut()
                .take(sz::WEAPON_LOCATION_DAMAGE_COUNT)
                .enumerate()
            {
                *value = stream.f32_at(ptr, index * 4).ok()?;
            }
            Some(multipliers)
        });
    if let Some(variant) = geometry.variant
        && u8_at(stream, variant, sz::WEAPON_VARIANT_DUAL_MAG_OFF) != 0
    {
        facts.dual_mag = Some(weapon_iw4::DualMagTimes {
            reload_ms: i32_at(stream, variant, sz::WEAPON_VARIANT_RELOAD_QUICK_TIME_OFF),
            reload_empty_ms: i32_at(
                stream,
                variant,
                sz::WEAPON_VARIANT_RELOAD_QUICK_EMPTY_TIME_OFF,
            ),
            add_ms: i32_at(stream, body, sz::WEAPON_DEF_RELOAD_QUICK_ADD_TIME_OFF),
            empty_add_ms: i32_at(stream, body, sz::WEAPON_DEF_RELOAD_QUICK_EMPTY_ADD_TIME_OFF),
        });
    }
    facts.can_hold_breath = facts.overlay_reticle != 0 && facts.weap_class != 11;
    facts.idle = WeaponIdleInputs {
        ads_idle_amount: f32_at(stream, body, sz::WEAPON_DEF_ADS_IDLE_AMOUNT_OFF),
        hip_idle_amount: f32_at(stream, body, sz::WEAPON_DEF_HIP_IDLE_AMOUNT_OFF),
        ads_idle_speed: f32_at(stream, body, sz::WEAPON_DEF_ADS_IDLE_SPEED_OFF),
        hip_idle_speed: f32_at(stream, body, sz::WEAPON_DEF_HIP_IDLE_SPEED_OFF),
        idle_crouch_factor: f32_at(stream, body, sz::WEAPON_DEF_IDLE_CROUCH_FACTOR_OFF),
        idle_prone_factor: f32_at(stream, body, sz::WEAPON_DEF_IDLE_PRONE_FACTOR_OFF),
    };
    facts.inherits_perks = true;
    facts.kick = capture_kick(stream, geometry);
    if facts.weap_type == weapon_iw4::WEAPTYPE_GAS {
        apply_t5_flame(stream, body, &mut facts);
    }
    facts
}

fn capture_kick(stream: &ZoneStream<'_>, geometry: &WeaponGeometry) -> WeaponKickFacts {
    let mut k = WeaponKickFacts::default();
    if let Some(variant) = geometry.variant {
        k.f_ads_view_kick_center_speed = f32_at(
            stream,
            variant,
            sz::WEAPON_VARIANT_ADS_VIEW_KICK_CENTER_SPEED_OFF,
        );
        k.f_hip_view_kick_center_speed = f32_at(
            stream,
            variant,
            sz::WEAPON_VARIANT_HIP_VIEW_KICK_CENTER_SPEED_OFF,
        );
    }
    let Some(body) = geometry.weap_def else {
        return k;
    };
    read_t5_fields!(stream, body, k;
        i32 {
            ads_gun_kick_reduced_kick_bullets => sz::WEAPON_DEF_ADS_GUN_KICK_REDUCED_BULLETS_OFF,
            hip_gun_kick_reduced_kick_bullets => sz::WEAPON_DEF_HIP_GUN_KICK_REDUCED_BULLETS_OFF,
        }
        f32 {
            gun_max_pitch => sz::WEAPON_DEF_GUN_MAX_PITCH_OFF,
            gun_max_yaw => sz::WEAPON_DEF_GUN_MAX_YAW_OFF,
            ads_gun_kick_reduced_kick_percent => sz::WEAPON_DEF_ADS_GUN_KICK_REDUCED_PERCENT_OFF,
            ads_gun_kick_pitch_min => sz::WEAPON_DEF_ADS_GUN_KICK_PITCH_MIN_OFF,
            ads_gun_kick_pitch_max => sz::WEAPON_DEF_ADS_GUN_KICK_PITCH_MAX_OFF,
            ads_gun_kick_yaw_min => sz::WEAPON_DEF_ADS_GUN_KICK_YAW_MIN_OFF,
            ads_gun_kick_yaw_max => sz::WEAPON_DEF_ADS_GUN_KICK_YAW_MAX_OFF,
            ads_gun_kick_accel => sz::WEAPON_DEF_ADS_GUN_KICK_ACCEL_OFF,
            ads_gun_kick_speed_max => sz::WEAPON_DEF_ADS_GUN_KICK_SPEED_MAX_OFF,
            ads_gun_kick_speed_decay => sz::WEAPON_DEF_ADS_GUN_KICK_SPEED_DECAY_OFF,
            ads_gun_kick_static_decay => sz::WEAPON_DEF_ADS_GUN_KICK_STATIC_DECAY_OFF,
            ads_view_kick_pitch_min => sz::WEAPON_DEF_ADS_VIEW_KICK_PITCH_MIN_OFF,
            ads_view_kick_pitch_max => sz::WEAPON_DEF_ADS_VIEW_KICK_PITCH_MAX_OFF,
            ads_view_kick_yaw_min => sz::WEAPON_DEF_ADS_VIEW_KICK_YAW_MIN_OFF,
            ads_view_kick_yaw_max => sz::WEAPON_DEF_ADS_VIEW_KICK_YAW_MAX_OFF,
            hip_gun_kick_reduced_kick_percent => sz::WEAPON_DEF_HIP_GUN_KICK_REDUCED_PERCENT_OFF,
            hip_gun_kick_pitch_min => sz::WEAPON_DEF_HIP_GUN_KICK_PITCH_MIN_OFF,
            hip_gun_kick_pitch_max => sz::WEAPON_DEF_HIP_GUN_KICK_PITCH_MAX_OFF,
            hip_gun_kick_yaw_min => sz::WEAPON_DEF_HIP_GUN_KICK_YAW_MIN_OFF,
            hip_gun_kick_yaw_max => sz::WEAPON_DEF_HIP_GUN_KICK_YAW_MAX_OFF,
            hip_gun_kick_accel => sz::WEAPON_DEF_HIP_GUN_KICK_ACCEL_OFF,
            hip_gun_kick_speed_max => sz::WEAPON_DEF_HIP_GUN_KICK_SPEED_MAX_OFF,
            hip_gun_kick_speed_decay => sz::WEAPON_DEF_HIP_GUN_KICK_SPEED_DECAY_OFF,
            hip_gun_kick_static_decay => sz::WEAPON_DEF_HIP_GUN_KICK_STATIC_DECAY_OFF,
            hip_view_kick_pitch_min => sz::WEAPON_DEF_HIP_VIEW_KICK_PITCH_MIN_OFF,
            hip_view_kick_pitch_max => sz::WEAPON_DEF_HIP_VIEW_KICK_PITCH_MAX_OFF,
            hip_view_kick_yaw_min => sz::WEAPON_DEF_HIP_VIEW_KICK_YAW_MIN_OFF,
            hip_view_kick_yaw_max => sz::WEAPON_DEF_HIP_VIEW_KICK_YAW_MAX_OFF,
        }
    );
    k
}

fn read_hide_tags(
    stream: &ZoneStream<'_>,
    strings: &ScriptStrings,
    arr: Option<Ptr>,
) -> Vec<String> {
    let Some(arr) = arr else { return Vec::new() };
    (0..sz::WEAPON_HIDE_TAG_COUNT)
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
