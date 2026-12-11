use super::*;

struct Registration {
    name: &'static str,
    default: &'static str,
    flags: u16,
    domain: Domain,
}

enum Domain {
    Bool,
    Float(f32, f32),
    Int(i32, i32),
    Vec3,
    Color,
    String,
}

const fn row(
    name: &'static str,
    default: &'static str,
    flags: u16,
    domain: Domain,
) -> Registration {
    Registration {
        name,
        default,
        flags,
        domain,
    }
}

const fn event_distance(name: &'static str, default: &'static str) -> Registration {
    row(name, default, 0xc4, Float(0.0, f32::MAX))
}

use Domain::{Bool, Color, Float, Int, Vec3};

#[rustfmt::skip]
const REGISTRATIONS: &[Registration] = &[
    row("player_sprintunlimited", "0", 0xc4, Bool),
    row("ui_hidemap", "0", 0x40, Bool),
    row("hud_drawhud", "1", 0x40, Bool),
    row("cg_drawhud", "1", 0, Bool),
    row("hud_showstance", "1", 0x40, Bool),
    row("hud_gasmaskoverlay", "0", 0x40, Bool),
    row("hud_fade_stance", "1.7", 0x44, Float(0., 30.)),
    row("cg_hudstanceflash", "1 1 1 1", 0, Color),
    row("ai_corpsecount", "16", 0x80, Int(0, 16)),
    event_distance("ai_foliageseethroughdist", "128"),
    row("hud_missionfailed", "0", 0x40, Bool),
    row("cg_cinematicfullscreen", "1", 0x40, Bool),
    event_distance("ai_eventdistfootstep", "256"),
    event_distance("ai_eventdistfootstepwalk", "128"),
    event_distance("ai_eventdistfootstepsprint", "400"),
    event_distance("ai_eventdistnewenemy", "1024"),
    event_distance("ai_eventdistpain", "512"),
    event_distance("ai_eventdistdeath", "1024"),
    event_distance("ai_eventdistexplosion", "1024"),
    event_distance("ai_eventdistgrenadeping", "512"),
    event_distance("ai_eventdistprojping", "128"),
    event_distance("ai_eventdistgunshot", "2048"),
    event_distance("ai_eventdistgunshotteam", "2048"),
    event_distance("ai_eventdistsilencedshot", "128"),
    event_distance("ai_eventdistprojimpact", "256"),
    event_distance("ai_eventdistbadplace", "256"),
    event_distance("ai_busyeventdistfootstep", "256"),
    event_distance("ai_busyeventdistfootstepwalk", "128"),
    event_distance("ai_busyeventdistfootstepsprint", "256"),
    event_distance("ai_busyeventdistnewenemy", "256"),
    event_distance("ai_busyeventdistpain", "256"),
    event_distance("ai_busyeventdistdeath", "256"),
    event_distance("ai_busyeventdistexplosion", "1024"),
    event_distance("ai_busyeventdistgrenadeping", "256"),
    event_distance("ai_busyeventdistprojping", "128"),
    event_distance("ai_busyeventdistgunshot", "400"),
    event_distance("ai_busyeventdistgunshotteam", "256"),
    event_distance("ai_busyeventdistsilencedshot", "128"),
    event_distance("ai_busyeventdistbullet", "128"),
    event_distance("ai_busyeventdistprojimpact", "256"),
    row("ai_accuracydistscale", "1", 0xc4, Float(f32::MIN_POSITIVE, f32::MAX)),
    row("ufohitstriggers", "0", 0xc4, Bool),
    row("ui_campaign", "american", 0x40, Domain::String),
    row("painvisionlerpinrate", "10", 4, Float(0., 30.)),
    row("painvisionlerpoutrate", "0.3", 4, Float(0., 30.)),
    row("player_dmgtimer_timeperpoint", "100", 0xc, Float(0., f32::MAX)),
    row("player_dmgtimer_maxtime", "750", 0xc, Float(0., f32::MAX)),
    row("player_damagemultiplier", "1", 0xc4, Float(0., 1000.)),
    row("player_radiusdamagemultiplier", "1", 0xc4, Float(0., 1000.)),
    row("player_meleedamagemultiplier", "1", 0xc4, Float(0., 1000.)),
    row("g_friendlyfiredamagescale", "1", 0xc4, Float(0., 1000.)),
    row("g_knockback", "1000", 0x80, Float(-f32::MAX, f32::MAX)),
    row("player_deathinvulnerabletomelee", "0", 0xc4, Bool),
    row("player_deathinvulnerabletoprojectile", "1", 0xc4, Bool),
    row("g_deathdelay", "3000", 0x41, Int(0, i32::MAX)),
    row("g_reloading", "0", 0x2000, Int(0, 4)),
    row("con_typewritercolorbase", "1 1 1", 0x40, Vec3),
    row("compass", "1", 0x40, Bool),
    row("ammocounterhide", "0", 0x40, Bool),
    row("objectivealpha", "0.6", 0x44, Float(0., f32::MAX)),
    row("snd_slavefadetime", "500", 4, Int(0, 5000)),
    row("ai_friendlysuppression", "1", 0xc4, Bool),
    row("ai_friendlyfireblockduration", "2000", 0xc4, Int(0, i32::MAX)),
    row("ai_eventdistbullet", "128", 0xc4, Float(0., f32::MAX)),
    row("g_friendlynamedist", "15000", 0xc4, Float(0.0, 15000.0)),
    row("g_gameskill_player_1", "1", 2, Int(0, 3)),
    row("g_gameskill_player_2", "1", 2, Int(0, 3)),
    row("scr_dof_enable", "1", 0xc4, Bool),
    row("cg_fov", "65", 0x40, Float(1.0, 160.0)),
    row("cg_fovscale", "1", 0x40, Float(0.2, 2.0)),
    row("g_speed", "190", 0xc0, Int(i32::MIN, i32::MAX)),
    row("sv_saveonstartmap", "0", 0x40, Bool),
    row("r_lightgridenabletweaks", "0", 0x48, Bool),
    row("r_lightgridintensity", "1", 0x48, Float(0., 2.)),
    row("r_lightgridcontrast", "0", 0x48, Float(-1., 1.)),
    row("r_lightgridusetweakedvalues", "1", 0, Bool),
    row("r_lightcachelessfrequentperiod", "10", 0, Int(1, 100)),
    row("r_lightcachelessfrequentmaxdistance", "64", 0, Float(0., 10000.)),
    row("r_herolighting", "1", 0, Bool),
];

pub(crate) fn install(world: &mut World) {
    let runtime = &mut world.match_script;
    for registration in REGISTRATIONS {
        let pending = runtime.latched_dvars.remove(registration.name);
        let value = pending
            .as_ref()
            .or_else(|| runtime.dvars.get(registration.name))
            .and_then(|value| normalize(registration.name, value))
            .unwrap_or_else(|| registration.default.to_owned());
        runtime.dvars.insert(registration.name.into(), value);
    }
}

fn registration(name: &str) -> Option<&'static Registration> {
    REGISTRATIONS.iter().find(|row| row.name == name)
}

fn has_flag(name: &str, flag: u16) -> bool {
    REGISTRATIONS
        .iter()
        .any(|row| row.name == name && row.flags & flag != 0)
}

pub(super) fn is_latched(name: &str) -> bool {
    has_flag(name, 2)
}

pub(crate) fn is_saved(name: &str) -> bool {
    has_flag(name, 0x40)
}

pub(super) fn normalize(name: &str, value: &str) -> Option<String> {
    let Some(registration) = registration(name) else {
        return Some(value.to_owned());
    };
    match registration.domain {
        Domain::String => Some(value.to_owned()),
        Domain::Vec3 | Domain::Color => {
            let count = if matches!(registration.domain, Domain::Color) {
                4
            } else {
                3
            };
            let values: Vec<_> = value.split_whitespace().map(atof).collect();
            (values.len() == count
                && values
                    .iter()
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v)))
            .then(|| {
                values
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
        }
        Domain::Bool => Some(i32::from(atoi(value) != 0).to_string()),
        Domain::Int(min, max) => {
            let value = atoi(value);
            (min..=max).contains(&value).then(|| value.to_string())
        }
        Domain::Float(min, max) => {
            let value = atof(value) as f32;
            (value.is_finite() && (min..=max).contains(&value)).then(|| value.to_string())
        }
    }
}

pub(super) fn set(world: &mut World, args: &[Value]) -> Result<Value, String> {
    let name = dvar_name(args)?;
    let registration = registration(&name)
        .filter(|_| world.match_script.dvars.contains_key(&name))
        .ok_or_else(|| format!("SetSavedDvar(): The dvar \"{name}\" does not exist"))?;
    if registration.flags & 0x40 == 0 {
        return Err("SetSavedDvar can only be called on a dvar with the savegame flag".into());
    }
    let value = dvar_value(args)?.replace('"', "'");
    set_script_dvar(world, &name, &value);
    Ok(Value::Undefined)
}

pub(crate) fn movement_speed(world: &World) -> Option<i32> {
    if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
        return None;
    }
    world.match_script.dvars.get("g_speed")?.parse().ok()
}

pub(crate) fn sprint_unlimited(world: &World) -> bool {
    world.round_script.profile == asset_core::RuntimeProfile::Campaign
        && world
            .match_script
            .dvars
            .get("player_sprintunlimited")
            .is_some_and(|value| value == "1")
}
