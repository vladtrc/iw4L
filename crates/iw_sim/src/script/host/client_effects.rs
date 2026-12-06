use super::args::{float, optional, string};
use super::natives::player::player;
use crate::SimWorld as World;
use crate::script::Namespace::{Function, Method};
use crate::script::{NativeRegistry, Value};
use crate::world::ClientId;

pub(crate) fn register(registry: &mut NativeRegistry) {
    crate::script::host::registry::native_rows!(registry;
        Method, "playlocalsound" => |world, receiver, args| {
            local_sound(world, receiver, args, false)
        },
        Method, "stoplocalsound" => |world, receiver, args| {
            local_sound(world, receiver, args, true)
        },
    );

    registry.register(Method, "setdepthoffield", |world, receiver, args| {
        let client = player(world, receiver)?;
        let dof = depth_of_field(args)?;
        edit_view(world, client, |view| view.depth_of_field = dof);
        Ok(Value::Undefined)
    });

    macro_rules! vision_channel {
        ($global:literal, $player:literal, $field:ident) => {
            registry.register(Function, $global, |world, _, args| {
                let vision = vision_change(world, args)?;
                for client in world.client_ids_sorted() {
                    world.client_meta_mut(client).view_effects.$field = None;
                }
                world.round_script.engine.$field = Some(vision);
                Ok(Value::Undefined)
            });
            registry.register(Method, $player, |world, receiver, args| {
                let client = player(world, receiver)?;
                let vision = vision_change(world, args)?;
                edit_view(world, client, |view| view.$field = Some(vision));
                Ok(Value::Undefined)
            });
        };
    }
    vision_channel!("visionsetnaked", "visionsetnakedforplayer", naked_vision);
    vision_channel!(
        "visionsetthermal",
        "visionsetthermalforplayer",
        thermal_vision
    );
    vision_channel!(
        "visionsetmissilecam",
        "visionsetmissilecamforplayer",
        missile_vision
    );
    vision_channel!("visionsetnight", "visionsetnightforplayer", night_vision);
    vision_channel!("visionsetpain", "visionsetpainforplayer", pain_vision);
    crate::script::host::registry::native_rows!(registry;
        Function, "setblur" => |world, _, args| {
            if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
                return Err("setBlur requires the campaign native contract".into());
            }
            let (to, duration_ms) = campaign_blur(args)?;
            let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
            for client in world.client_ids_sorted() {
                change_blur(
                    &mut world.client_meta_mut(client).view_effects,
                    now,
                    to,
                    duration_ms,
                );
            }
            Ok(Value::Undefined)
        },
        Method, "setblurforplayer" => |world, receiver, args| {
            let client = player(world, receiver)?;
            let (to, duration_ms) =
                if world.round_script.profile == asset_core::RuntimeProfile::Campaign {
                    campaign_blur(args)?
                } else {
                    let to = float(args, 0)?;
                    let seconds = optional(args, 1, float)?.unwrap_or(0.0);
                    if args.len() > 2
                        || !to.is_finite()
                        || to < 0.0
                        || !seconds.is_finite()
                        || seconds < 0.0
                    {
                        return Err(
                            "setBlurForPlayer requires a nonnegative blur and transition time".into(),
                        );
                    }
                    (to, (seconds * 1000.0).round() as i32)
                };
            let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
            edit_view(world, client, |view| {
                change_blur(view, now, to, duration_ms)
            });
            Ok(Value::Undefined)
        },
    );
    super::rumble::register(registry);
}

pub(crate) fn register_iw4(registry: &mut NativeRegistry) {
    registry.register(Method, "setwatersheeting", |world, receiver, args| {
        let client = player(world, receiver)?;
        if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
            return Err("setWaterSheeting requires the campaign native contract".into());
        }
        let mode = super::args::int(args, 0)?;
        let duration_ms = if args.len() == 2 {
            let seconds = float(args, 1)?;
            let milliseconds = seconds * 1000.0;
            if !milliseconds.is_finite()
                || !(i32::MIN as f32..i32::MAX as f32).contains(&milliseconds)
            {
                return Err("water sheeting duration is outside the millisecond range".into());
            }
            milliseconds as i32
        } else {
            0
        };
        let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
        edit_view(world, client, |view| {
            view.water_sheeting =
                (mode != 0).then(|| crate::ScriptWaterSheeting::new(now, duration_ms));
        });
        Ok(Value::Undefined)
    });
}

fn campaign_blur(args: &[Value]) -> Result<(f32, i32), String> {
    let to = float(args, 0)?;
    let seconds = float(args, 1)?;
    if !to.is_finite() || to < 0.0 || !seconds.is_finite() || seconds < 0.0 {
        return Err("setBlur requires a nonnegative blur and transition time".into());
    }
    Ok((to, (seconds * 1000.0) as i32))
}

fn change_blur(view: &mut crate::ViewEffects, now: i32, to: f32, duration_ms: i32) {
    view.blur = Some(crate::ScriptBlur {
        from: view.blur.map_or(0.0, |blur| blur.sample(now)),
        to,
        set_ms: now,
        duration_ms,
    });
}

fn local_sound(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    stop: bool,
) -> Result<Value, String> {
    let client = player(world, receiver)?;
    let alias = string(args, 0)?;
    let alias_index = world.sound_alias_index(&alias);
    world.push_local_sound(crate::PendingLocalSound {
        recipient: ClientId(client),
        stop,
        alias_index,
    });
    Ok(Value::Undefined)
}

fn vision_change(world: &World, args: &[Value]) -> Result<crate::VisionChange, String> {
    if args.len() > 2 {
        return Err("USAGE: VisionSetNaked( <visionset name>, <transition time> )".into());
    }
    let name = string(args, 0)?;
    let seconds = optional(args, 1, float)?.unwrap_or(1.0);
    Ok(crate::VisionChange {
        name,
        duration_ms: (seconds * 1000.0).round() as i32,
        set_ms: crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick),
    })
}

fn depth_of_field(args: &[Value]) -> Result<crate::ScriptDepthOfField, String> {
    if args.len() != 6 {
        return Err("Incorrect number of parameters".into());
    }
    let [
        near_start,
        near_end,
        far_start,
        far_end,
        near_blur,
        far_blur,
    ] = [0, 1, 2, 3, 4, 5].map(|i| float(args, i));
    let (near_start, near_end, far_start, far_end) = (near_start?, near_end?, far_start?, far_end?);
    let (near_blur, far_blur) = (near_blur?, far_blur?);
    for (value, what) in [
        (near_start, "near start"),
        (near_end, "near end"),
        (far_start, "far start"),
        (far_end, "far end"),
    ] {
        if value < 0.0 {
            return Err(format!("{what} must be >= 0"));
        }
    }
    if !(4.0..=10.0).contains(&near_blur) {
        return Err("near blur should be between 4 and 10".into());
    }
    if far_blur < 0.0 || near_blur < far_blur {
        return Err("far blur should be >= 0 and <= near blur".into());
    }
    let (near_start, near_end) = if near_end <= near_start {
        (0.0, 0.0)
    } else {
        (near_start, near_end)
    };
    let (far_start, far_end) = if far_end <= far_start || far_blur == 0.0 {
        (0.0, 0.0)
    } else {
        (far_start, far_end)
    };
    Ok(crate::ScriptDepthOfField {
        near_start,
        near_end,
        far_start,
        far_end,
        near_blur,
        far_blur,
    })
}

fn edit_view(world: &mut World, client: u32, edit: impl FnOnce(&mut crate::ViewEffects)) {
    if world.client_meta(ClientId(client)).is_some() {
        edit(&mut world.client_meta_mut(ClientId(client)).view_effects);
    }
}
