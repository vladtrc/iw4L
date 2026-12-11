use super::*;
use crate::script::host::args::int;

fn campaign(world: &World) -> Result<(), String> {
    if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
        return Err("savegame natives require campaign mode".into());
    }
    Ok(())
}

pub(super) fn register(registry: &mut NativeRegistry) {
    use Namespace::Function;
    for name in ["missionsuccess", "changelevel"] {
        registry.register(Function, name, |world, _, args| {
            campaign(world)?;
            let level = string(args, 0)?.to_ascii_lowercase();
            if level.is_empty()
                || !level
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            {
                return Err(
                    "campaign level name must contain letters, digits or underscores".into(),
                );
            }
            let runtime = &mut world.round_script;
            if runtime.next_campaign_level.is_none() {
                runtime.next_campaign_level = Some(level);
            }
            Ok(Value::Undefined)
        });
    }
    crate::script::host::registry::native_rows!(registry;
        Function, "missionfailed" => |world, _, _| {
            crate::campaign_reload::request(world, crate::CampaignReloadCause::MissionFailed)?;
            Ok(Value::Undefined)
        },
        Function, "issavesuccessful" => |world, _, _| {
            campaign(world)?;
            Ok(Value::Int(
                world.save_memory.as_ref().expect("save_memory").successful().into(),
            ))
        },
        Function, "issaverecentlyloaded" => |world, _, _| {
            campaign(world)?;
            let now = world
                .round_script.vm.last_tick
                .unwrap_or(crate::Tick(0));
            Ok(Value::Int(
                world.save_memory.as_ref().expect("save_memory").recently_loaded(now).into(),
            ))
        },
        Function, "savegame" => |world, _, args| {
            request(world, args, true)?;
            Ok(Value::Undefined)
        },
        Function, "savegamenocommit" => |world, _, args| {
            request(world, args, false).map(Value::Int)
        },
        Function, "commitwouldbevalid" => |world, _, args| {
            campaign(world)?;
            let id = int(args, 0)?;
            Ok(Value::Int(
                world
                    .save_memory.as_ref().expect("save_memory").commit_would_be_valid(id)
                    .into(),
            ))
        },
        Function, "commitsave" => |world, _, args| {
            campaign(world)?;
            let id = int(args, 0)?;
            world.save_memory.as_mut().expect("save_memory").commit(id)?;
            Ok(Value::Undefined)
        },
    );
}

fn request(world: &mut World, args: &[Value], commit: bool) -> Result<i32, String> {
    campaign(world)?;
    let label = string(args, 0)?;
    let label = if label.is_empty() {
        "auto".into()
    } else {
        label
    };
    let description = match args.get(1) {
        None => String::new(),
        Some(Value::LocalizedString(text)) => text.to_string(),
        _ => return Err("parameter 2 is not a localized string".into()),
    };
    let image = if args.len() > 2 {
        string(args, 2)?
    } else {
        "$default".into()
    };
    let suppress_print = args.len() > 3 && int(args, 3)? != 0;
    if world
        .round_script
        .vm
        .last_tick
        .is_none_or(|tick| tick.0 == 0)
    {
        return Err("cannot save before level time has advanced".into());
    }
    if world
        .match_script
        .dvars
        .get("g_reloading")
        .is_some_and(|value| atoi(value) != 0)
    {
        return Err("cannot save while reloading the level".into());
    }
    world.save_memory.as_mut().expect("save_memory").request(
        crate::CampaignSaveInfo {
            id: 0,
            label,
            description,
            image,
            suppress_print,
        },
        commit,
    )
}
