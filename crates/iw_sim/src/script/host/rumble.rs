use super::args::{string, vector};
use super::natives::engine::entity_id;
use crate::SimWorld as World;
use crate::script::host::registry::{engine_fns, entity_methods};
use crate::script::{NativeRegistry, Value};
use entity_iw4::EntityEventKind;

fn alias_index(world: &World, args: &[Value]) -> Result<i32, String> {
    let name = string(args, 0)?;
    world
        .match_script
        .precached
        .get(&("rumble", name.clone()))
        .copied()
        .ok_or_else(|| format!("rumble {name} was not precached"))
}

fn emit(world: &mut World, kind: EntityEventKind, number: i32, origin: [f32; 3], index: i32) {
    let tick = world.step_request.as_ref().expect("step_request").tick;
    world.push_entity_event(
        tick,
        crate::EventAudience::All,
        kind,
        crate::EntityEventPayload {
            number,
            origin,
            event_parm: index,
            ..Default::default()
        },
    );
}

fn entity_change(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    kind: EntityEventKind,
) -> Result<Value, String> {
    let id = entity_id(world, receiver)?;
    let index = alias_index(world, args)?;
    if args.len() != 1 {
        return Err("entity rumble requires one rumble name".into());
    }
    let number = world.round_script.entities[&id].number;
    let origin = match super::players::entity_field(world, id, "origin") {
        Value::Vector(origin) => origin,
        _ => [0.0; 3],
    };
    emit(world, kind, number, origin, index);
    Ok(Value::Undefined)
}

fn position_change(world: &mut World, args: &[Value], message: &str) -> Result<Value, String> {
    if args.len() != 2 {
        return Err(message.into());
    }
    let index = alias_index(world, args)?;
    let origin = vector(args, 1)?;
    if origin.iter().any(|v| !v.is_finite()) {
        return Err("rumble position must be finite".into());
    }
    emit(
        world,
        EntityEventKind::PLAY_RUMBLE_ON_POS,
        i32::from(clipmap_iw4::trace::ENTITYNUM_WORLD),
        origin,
        index,
    );
    Ok(Value::Undefined)
}

pub(crate) fn register(registry: &mut NativeRegistry) {
    entity_methods!(registry, result;
        "playrumbleonentity" => |world, receiver, args| entity_change(world, receiver, args, EntityEventKind::PLAY_RUMBLE_ON_ENT),
        "playrumblelooponentity" => |world, receiver, args| entity_change(world, receiver, args, EntityEventKind::PLAY_RUMBLE_ON_ENT),
        "stoprumble" => |world, receiver, args| entity_change(world, receiver, args, EntityEventKind::STOP_RUMBLE),
        "vibrate" => |_world, _receiver, _args| Ok(Value::Undefined),
    );
    engine_fns!(registry, result;
        "playrumbleonposition" => |world, args| position_change(world, args, "playRumbleOnPosition requires a name and position"),
        "playrumblelooponposition" => |world, args| position_change(world, args, "playRumbleLoopOnPosition requires a name and position"),
        "stopallrumbles" set => |world, _| {
            emit(
                world,
                EntityEventKind::STOP_RUMBLE,
                i32::from(clipmap_iw4::trace::ENTITYNUM_WORLD),
                [0.0; 3],
                0,
            );
        },
    );
}
