use super::captured::remap_iw5_weap_type;
use asset_game::{WeaponBodyFacts, WeaponKickFacts};
use ext_iw5_fastfile::{Ptr, WeaponGeometry, ZonePtr, ZoneStream, size as sz};
use weapon_iw4::WeaponIdleInputs;

pub(super) fn i32_at_iw5(stream: &ZoneStream<'_>, body: Ptr, x86: usize, x64: usize) -> i32 {
    stream.i32_at(body, stream.layout(x86, x64)).unwrap_or(0)
}

fn u8_at_iw5(stream: &ZoneStream<'_>, body: Ptr, x86: usize, x64: usize) -> u8 {
    stream.u8_at(body, stream.layout(x86, x64)).unwrap_or(0)
}

fn f32_at_iw5(stream: &ZoneStream<'_>, body: Ptr, x86: usize, x64: usize) -> f32 {
    stream.f32_at(body, stream.layout(x86, x64)).unwrap_or(0.0)
}

macro_rules! read_iw5_fields {
    ($stream:expr, $body:expr, $target:expr;
        $(i32 { $($ifield:ident => ($ix86:expr, $ix64:expr)),* $(,)? })?
        $(f32 { $($ffield:ident => ($fx86:expr, $fx64:expr)),* $(,)? })?
        $(bool { $($bfield:ident => ($bx86:expr, $bx64:expr)),* $(,)? })?
    ) => {
        $($($target.$ifield = i32_at_iw5($stream, $body, $ix86, $ix64);)*)?
        $($($target.$ffield = f32_at_iw5($stream, $body, $fx86, $fx64);)*)?
        $($($target.$bfield = u8_at_iw5($stream, $body, $bx86, $bx64) != 0;)*)?
    };
}

pub(super) fn capture_iw5_body_facts(
    stream: &ZoneStream<'_>,
    geometry: &WeaponGeometry,
) -> WeaponBodyFacts {
    let mut facts = WeaponBodyFacts {
        body_resolved: geometry.weap_def.is_some(),
        fire_time_ms: geometry.fire_time_ms,
        clip_size: geometry.clip_size,
        weap_type: remap_iw5_weap_type(geometry.weap_type),
        weap_class: geometry.weap_class,
        fire_type: geometry.fire_type,
        move_speed_scale: geometry.move_speed_scale,
        ads_move_speed_scale: geometry.ads_move_speed_scale,
        ads_overlay_width: geometry.ads_overlay_width,
        ads_overlay_height: geometry.ads_overlay_height,
        overlay_reticle: geometry.overlay_reticle,
        overlay_interface: geometry.overlay_interface,
        ads_zoom_fov: geometry.ads_zoom_fov,
        ads_zoom_in_frac: geometry.ads_zoom_in_frac,
        ads_zoom_out_frac: geometry.ads_zoom_out_frac,
        ads_in_rate: geometry.ads_in_rate,
        ads_out_rate: geometry.ads_out_rate,
        impact_type: geometry.impact_type,
        penetrate_multiplier: geometry.penetrate_multiplier,
        motion_tracker: geometry.motion_tracker,
        kick: WeaponKickFacts {
            f_ads_view_kick_center_speed: geometry.ads_view_kick_center_speed,
            f_hip_view_kick_center_speed: geometry.hip_view_kick_center_speed,
            ..Default::default()
        },
        ..WeaponBodyFacts::default()
    };
    let Some(body) = geometry.weap_def else {
        return facts;
    };
    read_iw5_fields!(stream, body, facts.kick;
        i32 {
            ads_gun_kick_reduced_kick_bullets => (sz::WEAPON_DEF_ADS_GUN_KICK_REDUCED_KICK_BULLETS_OFF, 1828),
            hip_gun_kick_reduced_kick_bullets => (sz::WEAPON_DEF_HIP_GUN_KICK_REDUCED_KICK_BULLETS_OFF, 1896),
        }
        f32 {
            gun_max_pitch => (sz::WEAPON_DEF_GUN_MAX_PITCH_OFF, 1496),
            gun_max_yaw => (sz::WEAPON_DEF_GUN_MAX_YAW_OFF, 1500),
            ads_gun_kick_reduced_kick_percent => (sz::WEAPON_DEF_ADS_GUN_KICK_REDUCED_KICK_PERCENT_OFF, 1832),
            ads_gun_kick_pitch_min => (sz::WEAPON_DEF_ADS_GUN_KICK_PITCH_MIN_OFF, 1836),
            ads_gun_kick_pitch_max => (sz::WEAPON_DEF_ADS_GUN_KICK_PITCH_MAX_OFF, 1840),
            ads_gun_kick_yaw_min => (sz::WEAPON_DEF_ADS_GUN_KICK_YAW_MIN_OFF, 1844),
            ads_gun_kick_yaw_max => (sz::WEAPON_DEF_ADS_GUN_KICK_YAW_MAX_OFF, 1848),
            ads_gun_kick_accel => (sz::WEAPON_DEF_ADS_GUN_KICK_ACCEL_OFF, 1852),
            ads_gun_kick_speed_max => (sz::WEAPON_DEF_ADS_GUN_KICK_SPEED_MAX_OFF, 1856),
            ads_gun_kick_speed_decay => (sz::WEAPON_DEF_ADS_GUN_KICK_SPEED_DECAY_OFF, 1860),
            ads_gun_kick_static_decay => (sz::WEAPON_DEF_ADS_GUN_KICK_STATIC_DECAY_OFF, 1864),
            ads_view_kick_pitch_min => (sz::WEAPON_DEF_ADS_VIEW_KICK_PITCH_MIN_OFF, 1868),
            ads_view_kick_pitch_max => (sz::WEAPON_DEF_ADS_VIEW_KICK_PITCH_MAX_OFF, 1872),
            ads_view_kick_yaw_min => (sz::WEAPON_DEF_ADS_VIEW_KICK_YAW_MIN_OFF, 1876),
            ads_view_kick_yaw_max => (sz::WEAPON_DEF_ADS_VIEW_KICK_YAW_MAX_OFF, 1880),
            hip_gun_kick_reduced_kick_percent => (sz::WEAPON_DEF_HIP_GUN_KICK_REDUCED_KICK_PERCENT_OFF, 1900),
            hip_gun_kick_pitch_min => (sz::WEAPON_DEF_HIP_GUN_KICK_PITCH_MIN_OFF, 1904),
            hip_gun_kick_pitch_max => (sz::WEAPON_DEF_HIP_GUN_KICK_PITCH_MAX_OFF, 1908),
            hip_gun_kick_yaw_min => (sz::WEAPON_DEF_HIP_GUN_KICK_YAW_MIN_OFF, 1912),
            hip_gun_kick_yaw_max => (sz::WEAPON_DEF_HIP_GUN_KICK_YAW_MAX_OFF, 1916),
            hip_gun_kick_accel => (sz::WEAPON_DEF_HIP_GUN_KICK_ACCEL_OFF, 1920),
            hip_gun_kick_speed_max => (sz::WEAPON_DEF_HIP_GUN_KICK_SPEED_MAX_OFF, 1924),
            hip_gun_kick_speed_decay => (sz::WEAPON_DEF_HIP_GUN_KICK_SPEED_DECAY_OFF, 1928),
            hip_gun_kick_static_decay => (sz::WEAPON_DEF_HIP_GUN_KICK_STATIC_DECAY_OFF, 1932),
            hip_view_kick_pitch_min => (sz::WEAPON_DEF_HIP_VIEW_KICK_PITCH_MIN_OFF, 1936),
            hip_view_kick_pitch_max => (sz::WEAPON_DEF_HIP_VIEW_KICK_PITCH_MAX_OFF, 1940),
            hip_view_kick_yaw_min => (sz::WEAPON_DEF_HIP_VIEW_KICK_YAW_MIN_OFF, 1944),
            hip_view_kick_yaw_max => (sz::WEAPON_DEF_HIP_VIEW_KICK_YAW_MAX_OFF, 1948),
        }
    );
    read_iw5_fields!(stream, body, facts;
        i32 {
            kill_icon_ratio => (sz::WEAPON_DEF_KILL_ICON_RATIO_OFF, 1588),
            ammo_counter_clip => (sz::WEAPON_DEF_AMMO_COUNTER_CLIP_OFF, 836),
            start_ammo => (sz::WEAPON_DEF_START_AMMO_OFF, 840),
            i_reticle_side_size => (sz::WEAPON_DEF_RETICLE_SIDE_SIZE_OFF, 580),
            i_reticle_min_ofs => (sz::WEAPON_DEF_RETICLE_MIN_OFS_OFF, 584),
            ammo_index => (sz::WEAPON_DEF_AMMO_INDEX_OFF, 856),
            clip_index => (sz::WEAPON_DEF_CLIP_INDEX_OFF, 872),
            max_ammo => (sz::WEAPON_DEF_MAX_AMMO_OFF, 876),
            shots_per_fire => (sz::WEAPON_DEF_SHOTS_PER_FIRE_OFF, 880),
            melee_damage => (sz::WEAPON_DEF_MELEE_DAMAGE_OFF, 912),
            melee_time_ms => (sz::WEAPON_DEF_MELEE_TIME_OFF, 956),
            melee_delay_ms => (sz::WEAPON_DEF_MELEE_DELAY_OFF, 924),
            melee_charge_time_ms => (sz::WEAPON_DEF_MELEE_CHARGE_TIME_OFF, 960),
            melee_charge_delay_ms => (sz::WEAPON_DEF_MELEE_CHARGE_DELAY_OFF, 928),
            fire_delay_ms => (sz::WEAPON_DEF_FIRE_DELAY_OFF, 920),
            rechamber_time_ms => (sz::WEAPON_DEF_RECHAMBER_TIME_OFF, 936),
            rechamber_bolt_time_ms => (sz::WEAPON_DEF_RECHAMBER_BOLT_TIME_OFF, 940),
            rechamber_bolt_delay_ms => (sz::WEAPON_DEF_RECHAMBER_BOLT_DELAY_OFF, 944),
            reload_time_ms => (sz::WEAPON_DEF_RELOAD_TIME_OFF, 964),
            reload_empty_time_ms => (sz::WEAPON_DEF_RELOAD_EMPTY_TIME_OFF, 972),
            reload_add_time_ms => (sz::WEAPON_DEF_RELOAD_ADD_TIME_OFF, 976),
            reload_start_time_ms => (sz::WEAPON_DEF_RELOAD_START_TIME_OFF, 980),
            reload_start_add_time_ms => (sz::WEAPON_DEF_RELOAD_START_ADD_TIME_OFF, 984),
            reload_end_time_ms => (sz::WEAPON_DEF_RELOAD_END_TIME_OFF, 988),
            drop_time_ms => (sz::WEAPON_DEF_DROP_TIME_OFF, 992),
            raise_time_ms => (sz::WEAPON_DEF_RAISE_TIME_OFF, 996),
            quick_drop_time_ms => (sz::WEAPON_DEF_QUICK_DROP_TIME_OFF, 1004),
            quick_raise_time_ms => (sz::WEAPON_DEF_QUICK_RAISE_TIME_OFF, 1008),
            sprint_raise_time_ms => (sz::WEAPON_DEF_SPRINT_RAISE_TIME_OFF, 1024),
            sprint_loop_time_ms => (sz::WEAPON_DEF_SPRINT_LOOP_TIME_OFF, 1028),
            sprint_drop_time_ms => (sz::WEAPON_DEF_SPRINT_DROP_TIME_OFF, 1032),
            damage => (sz::WEAPON_DEF_DAMAGE_OFF, 904),
            min_damage => (sz::WEAPON_DEF_MIN_DAMAGE_OFF, 2144),
            min_player_damage => (sz::WEAPON_DEF_MIN_PLAYER_DAMAGE_OFF, 2148),
            offhand_class => (sz::WEAPON_DEF_OFFHAND_CLASS_OFF, 104),
            hold_fire_time_ms => (sz::WEAPON_DEF_HOLD_FIRE_TIME_OFF, 948),
            fuse_time_ms => (sz::WEAPON_DEF_FUSE_TIME_OFF, 1072),
            stickiness => (sz::WEAPON_DEF_STICKINESS_OFF, 1720),
            explosion_radius => (sz::WEAPON_DEF_EXPLOSION_RADIUS_OFF, 1612),
            explosion_radius_min => (sz::WEAPON_DEF_EXPLOSION_RADIUS_MIN_OFF, 1616),
            explosion_inner_damage => (sz::WEAPON_DEF_EXPLOSION_INNER_DAMAGE_OFF, 1620),
            explosion_outer_damage => (sz::WEAPON_DEF_EXPLOSION_OUTER_DAMAGE_OFF, 1624),
            projectile_speed => (sz::WEAPON_DEF_PROJECTILE_SPEED_OFF, 1640),
            projectile_speed_up => (sz::WEAPON_DEF_PROJECTILE_SPEED_UP_OFF, 1644),
            projectile_activate_dist => (sz::WEAPON_DEF_PROJECTILE_ACTIVATE_DIST_OFF, 1652),
            missile_guidance => (1380, 1788),
            ignition_delay_ms => (1388, 1796),
            projectile_explosion_type => (sz::WEAPON_DEF_PROJ_EXPLOSION_TYPE_OFF, 1680),
        }
        f32 {
            ads_aim_pitch => (1400, 1816),
            ads_crosshair_in_frac => (1404, 1820),
            ads_crosshair_out_frac => (1408, 1824),
            max_damage_range => (sz::WEAPON_DEF_MAX_DAMAGE_RANGE_OFF, 2152),
            min_damage_range => (sz::WEAPON_DEF_MIN_DAMAGE_RANGE_OFF, 2156),
            ricochet_chance => (sz::WEAPON_DEF_RICOCHET_CHANCE_OFF, 1728),
        }
        bool {
            silenced => (sz::WEAPON_DEF_SILENCED_OFF, 2459),
            flip_kill_icon => (sz::WEAPON_DEF_FLIP_KILL_ICON_OFF, 2455),
            inherits_perks => (sz::WEAPON_DEF_INHERITS_PERKS_OFF, 2435),
            rifle_bullet => (sz::WEAPON_DEF_RIFLE_BULLET_OFF, 2437),
            explosive_bullet => (sz::WEAPON_DEF_EXPLOSIVE_BULLET_OFF, 2444),
            bolt_action => (sz::WEAPON_DEF_BOLT_ACTION_OFF, 2439),
            aim_down_sight => (sz::WEAPON_DEF_AIM_DOWN_SIGHT_OFF, 2440),
            can_hold_breath => (sz::WEAPON_DEF_CAN_HOLD_BREATH_OFF, 2441),
            rechamber_while_ads => (sz::WEAPON_DEF_RECHAMBER_WHILE_ADS_OFF, 2443),
            ads_fire_only => (sz::WEAPON_DEF_ADS_FIRE_ONLY_OFF, 2448),
            no_partial_reload => (sz::WEAPON_DEF_NO_PARTIAL_RELOAD_OFF, 2456),
            segmented_reload => (sz::WEAPON_DEF_SEGMENTED_RELOAD_OFF, 2457),
            has_detonator => (sz::WEAPON_DEF_HAS_DETONATOR_OFF, 2466),
            timed_detonation => (sz::WEAPON_DEF_TIMED_DETONATION_OFF, 2468),
            projectile_rotates => (sz::WEAPON_DEF_ROTATE_OFF, 2469),
            cook_off_hold => (sz::WEAPON_DEF_COOK_OFF_HOLD_OFF, 2445),
            require_lock_to_fire => (1898, 2430),
            proj_impact_explode => (sz::WEAPON_DEF_PROJ_IMPACT_EXPLODE_OFF, 2462),
            stick_to_players => (sz::WEAPON_DEF_STICK_TO_PLAYERS_OFF, 2463),
        }
    );
    let hip_start = stream.layout(sz::WEAPON_DEF_HIP_SPREAD_STAND_MIN_OFF, 1420);
    facts.apply_hip_spread(std::array::from_fn(|i| {
        stream.f32_at(body, hip_start + i * 4).unwrap_or(0.0)
    }));
    facts.knife_model = u32::from(matches!(
        stream.ptr_at(body, stream.layout(sz::WEAPON_DEF_KNIFE_MODEL_OFF, 776)),
        Ok(ZonePtr::Offset(_) | ZonePtr::Following | ZonePtr::Insert)
    ));
    facts.alternate_raise_time_ms = geometry.alternate_raise_time_ms;
    facts.alternate_drop_time_ms = geometry.alternate_drop_time_ms;
    if u8_at_iw5(stream, body, sz::WEAPON_DEF_CAN_VARIABLE_ZOOM_OFF, 2442) != 0 {
        facts.scope_zoom = weapon_iw4::ScopeZoom::from_fovs([25.0, 15.0, 8.0]);
    }
    facts.select_requires_ammo = Some(
        u8_at_iw5(
            stream,
            body,
            sz::WEAPON_DEF_DISABLE_SWITCH_TO_WHEN_EMPTY_OFF,
            2450,
        ) != 0,
    );
    facts.offhand_hold_is_cancelable = Some(
        u8_at_iw5(
            stream,
            body,
            sz::WEAPON_DEF_OFFHAND_HOLD_IS_CANCELABLE_OFF,
            2478,
        ) != 0,
    );
    facts.idle = WeaponIdleInputs {
        ads_idle_amount: f32_at_iw5(stream, body, sz::WEAPON_DEF_ADS_IDLE_AMOUNT_OFF, 1472),
        hip_idle_amount: f32_at_iw5(stream, body, sz::WEAPON_DEF_HIP_IDLE_AMOUNT_OFF, 1476),
        ads_idle_speed: f32_at_iw5(stream, body, sz::WEAPON_DEF_ADS_IDLE_SPEED_OFF, 1480),
        hip_idle_speed: f32_at_iw5(stream, body, sz::WEAPON_DEF_HIP_IDLE_SPEED_OFF, 1484),
        idle_crouch_factor: f32_at_iw5(stream, body, sz::WEAPON_DEF_IDLE_CROUCH_FACTOR_OFF, 1488),
        idle_prone_factor: f32_at_iw5(stream, body, sz::WEAPON_DEF_IDLE_PRONE_FACTOR_OFF, 1492),
    };
    let bounce_table = |x86, x64| -> Option<[f32; 31]> {
        let ZonePtr::Offset(p) = stream.ptr_at(body, stream.layout(x86, x64)).ok()? else {
            return None;
        };
        let table = stream.resolve_alias(p);
        let mut values = [0.0; 31];
        for (i, value) in values.iter_mut().enumerate() {
            *value = stream.f32_at(table, i * 4).ok()?;
        }
        Some(values)
    };
    facts.parallel_bounce = bounce_table(1352, 1744);
    facts.perpendicular_bounce = bounce_table(1356, 1752);
    facts
}
