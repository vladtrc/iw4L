use super::super::args::{arg, float, int, kind, optional, string, vector};
use super::super::arrays::new_array;
use super::super::hud;
use super::super::players;
use super::super::tables::perk_slot_code;
use crate::SimWorld as World;
use crate::script::Namespace::Method;
use crate::script::host::registry::{engine_fns, entity_methods};
use crate::script::{Arc, NativeRegistry, Value, runtime};
use crate::script_player;
use crate::world::ClientId;
use players::{LinkView, PlayerLink};

macro_rules! player_methods {
    ($registry:expr, $resolve:ident, $world:ident, $client:ident; $($name:literal => |$args:pat_param| $body:expr),* $(,)?) => {
        $($registry.register(Method, $name, |$world, receiver, $args| {
            let $client = $resolve($world, receiver)?;
            $body
        });)*
    };
}
macro_rules! player_setters {
    ($registry:expr, $resolve:ident, $world:ident, $client:ident; $($name:literal => |$args:pat_param| $body:expr),* $(,)?) => {
        $($registry.register(Method, $name, |$world, receiver, $args| {
            let $client = $resolve($world, receiver)?;
            { $body; Ok(Value::Undefined) }
        });)*
    };
}
macro_rules! player_getters {
    ($registry:expr, $resolve:ident, $world:ident, $client:ident; $($name:literal => |$args:pat_param| $body:expr),* $(,)?) => {
        $($registry.register(Method, $name, |$world, receiver, $args| {
            let $client = $resolve($world, receiver)?;
            Ok($body)
        });)*
    };
}

macro_rules! player_predicates {
    ($registry:expr; $($name:literal => $predicate:expr),* $(,)?) => {$(
        $registry.register(Method, $name, |world, receiver, _| {
            let id = client_of(world, receiver)?;
            Ok(Value::Int(world.player(id).is_some_and($predicate).into()))
        });
    )*};
}

pub fn player(world: &World, receiver: &Value) -> Result<u32, String> {
    match receiver {
        Value::Object(id) => world
            .round_script
            .player_client(*id)
            .ok_or_else(|| "receiver is not a player".into()),
        _ => Err("receiver is not a player".into()),
    }
}

fn slot(world: &mut World, client: u32) -> Result<&mut players::PlayerSlot, String> {
    world
        .round_script
        .players
        .get_mut(&client)
        .ok_or_else(|| "player has disconnected".into())
}

pub fn present(
    world: &mut World,
    receiver: &Value,
    key: &'static str,
    args: &[Value],
) -> Result<Value, String> {
    let client = player(world, receiver)?;
    slot(world, client)?.presented.insert(key, args.to_vec());
    Ok(Value::Undefined)
}

pub(crate) fn text(value: &Value) -> Result<Arc<str>, String> {
    match value {
        Value::String(s) => Ok(s.clone().into()),
        Value::LocalizedString(s) => Ok(s.clone()),
        Value::Int(n) => Ok(n.to_string().into()),
        Value::Vector(v) => Ok(format!("{} {} {}", v[0], v[1], v[2]).into()),
        Value::Float(f) => Ok(runtime::to_text(&Value::Float(*f))
            .unwrap_or(String::new())
            .into()),
        other => Err(format!("{} is not a string", kind(other))),
    }
}

fn client_dvar_value(value: &Value, params: &[Value]) -> Result<String, String> {
    let mut out = match value {
        Value::LocalizedString(key) => format!("@{key}"),
        other => text(other)?.to_string(),
    };
    for param in params {
        out.push(crate::HUD_PRINT_ARG_SEPARATOR);
        out.push_str(&text(param)?);
    }
    Ok(out)
}

fn publish_client_dvar(world: &mut World, client: u32, name: &str, value: String) {
    let value = if let Some(setting) = crate::TargetBoxDvar::named(name) {
        let Some(value) = setting.parse(&value) else {
            return;
        };
        let value = value.to_string();
        let runtime = &mut world.match_script;
        if runtime.local_presentation_client == Some(ClientId(client)) {
            runtime.pending_local_dvars.push((setting, value));
            return;
        }
        value
    } else {
        value
    };
    if world.client_meta(ClientId(client)).is_none() {
        return;
    }
    let dvars = &mut world.client_meta_mut(ClientId(client)).client_dvars;
    match dvars.iter_mut().find(|(key, _)| key == name) {
        Some(row) => row.1 = value,
        None => dvars.push((name.to_owned(), value)),
    }
}

pub(crate) fn send_menu_command(world: &mut World, client: u32, kind: crate::MenuCommandKind) {
    if world.client_meta(ClientId(client)).is_none() {
        return;
    }
    world
        .client_meta_mut(ClientId(client))
        .push_menu_command(kind);
}

fn data_keys(values: &[Value]) -> Result<Vec<structured_data_iw4::Key<'_>>, String> {
    values
        .iter()
        .map(|value| match value {
            Value::String(name) => {
                let bytes = name.as_bytes();
                let end = bytes
                    .iter()
                    .position(|byte| *byte == 0)
                    .unwrap_or(bytes.len());
                std::str::from_utf8(&bytes[..end])
                    .map(structured_data_iw4::Key::Name)
                    .map_err(|_| "player data key is not a schema name".to_owned())
            }
            Value::Int(index) => Ok(structured_data_iw4::Key::Index(*index)),
            other => Err(format!(
                "player data key must be a string or int, not {}",
                kind(other)
            )),
        })
        .collect()
}

fn cast_data_keys(
    store: &crate::PersistentDataStore,
    client: ClientId,
    values: &[Value],
) -> Result<Vec<Value>, String> {
    use structured_data_iw4::DataType as T;
    let mut converted = Vec::with_capacity(values.len());
    for (index, value) in values.iter().enumerate() {
        let keys = data_keys(&converted)?;
        let value = match store.path_type(client, &keys).map_err(data_error)? {
            T::Struct(_) | T::EnumArray(_) => {
                Value::String(super::super::args::byte_string(values, index)?)
            }
            T::IndexedArray(_) => match value {
                Value::Int(_) => value.clone(),
                other => {
                    return Err(format!(
                        "parameter {} is {}, not an int",
                        index + 1,
                        kind(other)
                    ));
                }
            },
            _ => {
                return Err(data_error(crate::PersistentDataError::Field(
                    structured_data_iw4::Error::ExtraKey,
                )));
            }
        };
        converted.push(value);
    }
    Ok(converted)
}

fn data_value<'a>(
    ty: structured_data_iw4::DataType,
    value: &'a Value,
) -> Result<structured_data_iw4::Value<'a>, String> {
    use structured_data_iw4::{DataType as T, Value as V};
    match (ty, value) {
        (T::Int | T::Byte | T::Short, Value::Int(n)) => Ok(V::Int(*n)),
        (T::Bool, Value::Int(n)) => Ok(V::Bool(*n != 0)),
        (T::Float, Value::Float(n)) => Ok(V::Float(*n)),
        (T::Float, Value::Int(n)) => Ok(V::Float(*n as f32)),
        (T::String(_), Value::String(s)) => Ok(V::Bytes(s.as_bytes())),
        (T::Enum(_), Value::String(s)) => std::str::from_utf8(s.as_bytes())
            .map(V::String)
            .map_err(|_| "player data value is not an enum name".to_owned()),
        _ => Err(format!(
            "{} is not a value for player data type {ty:?}",
            kind(value)
        )),
    }
}

fn data_error(error: crate::PersistentDataError) -> String {
    format!("player data: {error:?}")
}

pub(crate) fn check_data_write(world: &World) -> Result<(), String> {
    if world
        .round_script
        .program
        .as_ref()
        .is_some_and(|program| program.has_impure_scripts())
    {
        return Err("player data cannot be changed after loading external scripts".into());
    }
    if world
        .match_script
        .dvars
        .get("developer_script")
        .and_then(|value| value.parse::<i32>().ok())
        .is_some_and(|value| value != 0)
    {
        return Err("player data cannot be changed with developer_script enabled".into());
    }
    Ok(())
}

fn data_client(world: &mut World, client: u32) -> Result<ClientId, String> {
    slot(world, client)?;
    if world.client_meta(ClientId(client)).is_none() {
        return Err("player has disconnected".into());
    }
    Ok(ClientId(client))
}

pub(crate) fn write_class_data(
    world: &mut World,
    client: u32,
    fields: &[(Vec<Value>, Value)],
) -> Result<(), String> {
    if fields.is_empty() {
        return Ok(());
    }
    let keys = fields
        .iter()
        .map(|(keys, _)| data_keys(keys))
        .collect::<Result<Vec<_>, _>>()?;
    let store = &world.persistent_data;
    let values = fields
        .iter()
        .zip(&keys)
        .map(|((_, value), keys)| {
            data_value(
                store
                    .field_type(ClientId(client), keys)
                    .map_err(data_error)?,
                value,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;
    let writes = keys
        .iter()
        .zip(values)
        .map(|(keys, value)| (keys.as_slice(), value))
        .collect::<Vec<_>>();
    world
        .persistent_data
        .write_many(ClientId(client), &writes)
        .map_err(data_error)?;
    Ok(())
}

pub(crate) fn register(registry: &mut NativeRegistry) {
    entity_methods!(registry, result;
        "getnormalizedmovement" => |world, receiver, _| @[client = player] {
            let axes = slot(world, client)?.movement_input;
            let scale = i8::MAX as f32;
            Ok(Value::Vector([
                f32::from(axes[0]) / scale,
                f32::from(axes[1]) / scale,
                0.0,
            ]))
        },
    );
    players::campaign_damage::register(registry);
    players::links::register(registry);
    player_getters!(registry, player, world, client;
        "ishost" => |_| Value::Int((client == 0).into()),
        "getguid" => |_| Value::String(format!("{:016x}", u64::from(client) + 1).into()),
        "getxuid" => |_| Value::String(format!("{:x}", u64::from(client) + 1).into()),
    );
    for name in ["isusingonlinedataoffline", "getrestedtime"] {
        registry.register(Method, name, |world, receiver, _| {
            player(world, receiver)?;
            Ok(Value::Int(0))
        });
    }
    player_setters!(registry, player, world, client;
        "setclientdvar" => |args| {
            let name: Arc<str> = string(args, 0)?.to_ascii_lowercase().into();
            let value = text(arg(args, 1)?)?;
            let sent = client_dvar_value(arg(args, 1)?, &args[2..])?;
            slot(world, client)?.dvars.insert(name.clone(), value);
            publish_client_dvar(world, client, &name, sent);
        },
        "setclientdvars" => |args| {
            if args.len() % 2 != 0 {
                return Err("setclientdvars takes name/value pairs".into());
            }
            let mut pairs: Vec<(Arc<str>, Arc<str>)> = Vec::new();
            let mut sent = Vec::new();
            for i in (0..args.len()).step_by(2) {
                let name: Arc<str> = string(args, i)?.to_ascii_lowercase().into();
                sent.push((name.clone(), client_dvar_value(&args[i + 1], &[])?));
                pairs.push((name, text(&args[i + 1])?));
            }
            slot(world, client)?.dvars.extend(pairs);
            for (name, value) in sent {
                publish_client_dvar(world, client, &name, value);
            }
        },
    );
    for name in ["openmenu", "openpopupmenu", "openmenunomouse"] {
        registry.register(Method, name, |world, receiver, args| {
            let client = player(world, receiver)?;
            let menu: Arc<str> = string(args, 0)?.to_ascii_lowercase().into();
            if let Some(cs_index) = hud_iw4::script_menu_cs_index(&menu) {
                world.push_player_card_open(ClientId(client), cs_index);
            } else {
                send_menu_command(
                    world,
                    client,
                    crate::MenuCommandKind::Open(menu.to_string()),
                );
            }
            slot(world, client)?.menu = Some(menu);
            Ok(Value::Int(1))
        });
    }
    player_setters!(registry, player, world, client;
        "setcarddisplayslot" => |args| {
            let source = player(world, arg(args, 0)?)?;
            let card = int(args, 1)?;
            if !(0..hud_iw4::PLAYER_CARD_SCRIPT_SLOT_COUNT as i32).contains(&card) {
                return Err(format!("card display slot {card} is out of range"));
            }
            world.push_player_card_slot(
                ClientId(client),
                ClientId(source),
                card,
            );
        },
        "showhudsplash" => |args| {
            let splash = string(args, 0)?;
            let splash_slot = int(args, 1)?;
            if !(0..5).contains(&splash_slot) {
                return Err(format!("hud splash slot {splash_slot} is out of range"));
            }
            let optional_number = optional(args, 2, int)?.unwrap_or(0);
            world.push_hud_splash(
                ClientId(client),
                splash,
                splash_slot,
                optional_number,
            );
        },
        "closepopupmenu" => |_| {
            send_menu_command(world, client, crate::MenuCommandKind::ClosePopup);
            slot(world, client)?.menu = None;
        },
    );
    for name in ["closemenu", "closeingamemenu"] {
        registry.register(Method, name, |world, receiver, _| {
            let client = player(world, receiver)?;
            send_menu_command(world, client, crate::MenuCommandKind::CloseInGame);
            slot(world, client)?.menu = None;
            Ok(Value::Undefined)
        });
    }
    entity_methods!(registry, result;
        "getplayerdata" => |world, receiver, args| @[client = player] {
            let client = data_client(world, client)?;
            let store = &world.persistent_data;
            let converted = cast_data_keys(store, client, args)?;
            let keys = data_keys(&converted)?;
            if let Some((index, false)) = store.enum_index(client, &keys).map_err(data_error)? {
                diag::warn!(
                    Sim,
                    "gsc: invalid player data enum index {index}; using index zero"
                );
            }
            use structured_data_iw4::Value as V;
            Ok(match store.read(client, &keys).map_err(data_error)? {
                V::Int(n) => Value::Int(n),
                V::Bool(n) => Value::Int(n.into()),
                V::Float(n) => Value::Float(n),
                V::String(s) => Value::string(s),
                V::Bytes(s) => Value::byte_string(s),
            })
        },
    );
    player_setters!(registry, player, world, client;
        "setplayerdata" => |args| {
            check_data_write(world)?;
            let client = data_client(world, client)?;
            let (value, keys) = args
                .split_last()
                .ok_or("setplayerdata needs a key and a value")?;
            let converted =
                cast_data_keys(&world.persistent_data, client, keys)?;
            let keys = data_keys(&converted)?;
            let ty = world
                .persistent_data.field_type(client, &keys)
                .map_err(data_error)?;
            let value = if matches!(
                ty,
                structured_data_iw4::DataType::String(_) | structured_data_iw4::DataType::Enum(_)
            ) {
                Value::String(super::super::args::byte_string(args, args.len() - 1)?)
            } else {
                value.clone()
            };
            let value = data_value(ty, &value)?;
            world
                .persistent_data.write(client, &keys, value)
                .map_err(data_error)?;
        },
        "notifyonplayercommand" => |args| {
            if world.round_script.profile == asset_core::RuntimeProfile::Campaign {
                return super::super::commands::register(world, Some(client), args);
            }
            let notify: Arc<str> = super::super::args::byte_string(args, 0)?.symbol_key();
            let command: Arc<str> = string(args, 1)?.to_ascii_lowercase().into();
            let slot = slot(world, client)?;
            if !slot
                .commands
                .iter()
                .any(|(c, n)| *c == command && *n == notify)
            {
                slot.commands.push((command, notify));
            }
        },
        "setrank" => |args| {
            let rank = int(args, 0)?;
            let prestige = optional(args, 1, int)?.unwrap_or(0);
            if world.client_meta(ClientId(client)).is_some() {
                let meta = world.client_meta_mut(ClientId(client));
                meta.rank = rank;
                meta.prestige = prestige;
            }
        },
    );
    for name in ["updatescores", "updatedmscores"] {
        registry.register(Method, name, |world, receiver, _| {
            player(world, receiver)?;
            Ok(Value::Undefined)
        });
    }

    register_body(registry);
    register_inventory(registry);
    register_shield(registry);
    register_death(registry);

    player_methods!(registry, player, world, client;
        "sayall" => |args| hud::chat(world, client, false, args),
        "sayteam" => |args| hud::chat(world, client, true, args),
    );

    macro_rules! present_methods {
        ($($name:literal),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                present(world, receiver, $name, args)
            });
        )*};
    }
    present_methods!(
        "setcardtitle",
        "setcardicon",
        "setcardnameplate",
        "setweaponhudiconoverride",
        "pingplayer",
        "kc_regweaponforfxremoval",
        "forceusehinton",
        "forceusehintoff",
        "predictstreampos",
    );
    entity_methods!(registry, result;
        "getviewmodel" => |world, receiver, args| {
            if !args.is_empty() {
                return Err("getviewmodel expects no arguments".into());
            }
            let client = client_of(world, receiver)?;
            if world.round_script.profile == asset_core::RuntimeProfile::Campaign {
                return Ok(world
                    .client_meta(client)
                    .and_then(|meta| meta.viewmodel.as_deref())
                    .map_or(Value::Undefined, Value::string));
            }
            Ok(slot(world, client.0)?
                .presented
                .get("setviewmodel")
                .and_then(|args| args.first())
                .cloned()
                .unwrap_or(Value::Undefined))
        },
        "setviewmodel" set => |world, receiver, args| {
            if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
                return present(world, receiver, "setviewmodel", args);
            }
            let client = client_of(world, receiver)?;
            let name = string(args, 0)?.to_ascii_lowercase();
            if name.is_empty() {
                return Err("setviewmodel requires a nonempty model name".into());
            }
            world.set_script_viewmodel(client, name)?;
        },
        "isitemunlocked" => |world, receiver, args| {
            let client = data_client(world, player(world, receiver)?)?;
            let name = string(args, 0)?;
            let tables = &world.round_script.tables;
            let table = super::super::tables::table(tables, "mp/unlockTable.csv")
                .ok_or("unlock.missing_table")?;
            let Some(row) = super::super::tables::table_search(table, 0, &name) else {
                return Ok(Value::Int(1));
            };
            let requirement = gamemode_iw4::progression::UnlockRequirement::capture(
                table.cell(row, 2).unwrap_or(""),
                table.cell(row, 3).unwrap_or(""),
            )?;
            Ok(Value::Int(
                crate::progression::unlocked(world, client, &requirement)
                    .map_err(data_error)?
                    .into(),
            ))
        },
        "playerhide" set => |world, receiver, _| @[id = client_of] {
            if let Some(ps) = world.player_mut(id) {
                ps.e_flags |= playerstate_iw4::eflags::NODRAW;
            }
        },
        "playerforcedeathanim" => |world, receiver, args| @[id = client_of] {
            let inflictor = match args.first() {
                Some(Value::Object(obj)) if world.round_script.live(obj) => {
                    match players::entity_field(world, *obj, "origin") {
                        Value::Vector(v) => Some(v),
                        _ => None,
                    }
                }
                _ => None,
            };
            let means = optional(args, 1, string)?;
            let weapon = optional(args, 2, string)?;
            let hitloc = optional(args, 3, string)?;
            let v_dir = optional(args, 4, vector)?;
            let explosive_mod = matches!(
                means.as_deref(),
                Some(
                    "MOD_EXPLOSIVE_BULLET"
                        | "MOD_GRENADE"
                        | "MOD_GRENADE_SPLASH"
                        | "MOD_PROJECTILE"
                        | "MOD_PROJECTILE_SPLASH"
                        | "MOD_EXPLOSIVE"
                )
            );
            let hitloc = hitloc
                .and_then(|name| weapon_iw4::HITLOC_NAMES.iter().position(|n| *n == name))
                .map_or(0, |i| i as u8);
            let weapon = weapon.and_then(|name| world.weapon_index_by_script_name(&name));
            crate::damage::force_death_anim(
                world,
                id,
                weapon,
                explosive_mod,
                inflictor,
                hitloc,
                v_dir.unwrap_or([0.0; 3]),
            );
            Ok(Value::Int(0))
        },
        "isusingturret" => |world, receiver, _| @[id = client_of] {
            let using = world.player(id).is_some_and(|ps| {
                ps.e_flags
                    & (playerstate_iw4::eflags::TURRET_ACTIVE_PRONE
                        | playerstate_iw4::eflags::TURRET_ACTIVE_DUCK)
                    != 0
            });
            Ok(Value::Int(using.into()))
        },
        "getthirdpersoncrosshairoffset" => |world, receiver, _| {
            player(world, receiver)?;
            Ok(Value::Vector([0.0; 3]))
        },
    );
}

const PLAYER_ANIM_TREE: &str = "multiplayer";

fn tick(world: &World) -> crate::Tick {
    world.step_request.as_ref().expect("step_request").tick
}

fn maybe_player(world: &World, args: &[Value], index: usize) -> Option<ClientId> {
    match args.get(index) {
        Some(Value::Object(id)) => world.round_script.player_client(*id).map(ClientId),
        _ => None,
    }
}

fn entity_kind(
    world: &World,
    receiver: &Value,
) -> Option<(u64, super::super::entities::EntityKind)> {
    let Value::Object(id) = receiver else {
        return None;
    };
    world
        .round_script
        .entities
        .get(id)
        .map(|e| (*id, e.kind.clone()))
}

pub fn corpse_anim(world: &World, receiver: &Value) -> Result<Option<Arc<str>>, String> {
    match entity_kind(world, receiver) {
        Some((_, super::super::entities::EntityKind::Corpse { anim, .. })) => Ok(anim),
        _ => Err("receiver is not a corpse".into()),
    }
}

fn item_number(world: &World, receiver: &Value) -> Result<i32, String> {
    match entity_kind(world, receiver) {
        Some((id, super::super::entities::EntityKind::Item(number)))
            if world.round_script.can_receive_call(&id) =>
        {
            Ok(number)
        }
        _ => Err("receiver is not a weapon item".into()),
    }
}

pub(crate) fn animation_clip_or_branch(
    world: &mut World,
    args: &[Value],
    index: usize,
) -> Result<Option<Arc<xmodel_runtime::AnimClip>>, String> {
    let name = match arg(args, index)? {
        Value::Animation { tree, name } => {
            let runtime = &world.round_script;
            if let Some(definition) = runtime.anim_trees.get(&**tree) {
                let node = definition
                    .names
                    .iter()
                    .position(|node| node == &**name)
                    .ok_or_else(|| format!("animation '{name}' is not in tree '{tree}'"))?;
                return match &definition.definition.nodes()[node].kind {
                    xmodel_runtime::XAnimNodeKind::Leaf { clip, .. } => Ok(Some(clip.clone())),
                    _ => Ok(None),
                };
            }
            if runtime.profile == asset_core::RuntimeProfile::Campaign {
                return Err(format!("animation tree '{tree}' is not loaded"));
            }
            name.clone()
        }
        other => return Err(format!("{} is not an animation", kind(other))),
    };
    world
        .player_anim_clip_named(&name)
        .map(Some)
        .ok_or_else(|| format!("animation '{name}' is not loaded in the simulation"))
}

fn anim_clip(
    world: &mut World,
    args: &[Value],
    index: usize,
) -> Result<Arc<xmodel_runtime::AnimClip>, String> {
    animation_clip_or_branch(world, args, index)?
        .ok_or_else(|| "animation is not a primitive".into())
}

pub(crate) const SCAVENGER_ITEM_CLASS: &str = "scavenger_item";

pub(crate) fn new_item_entity(
    world: &mut World,
    number: i32,
    classname: &str,
) -> Result<Value, String> {
    let origin = world
        .dropped_item_by_number(number)
        .map_or([0.0; 3], |i| i.origin);
    let runtime = &mut world.round_script;
    let id = runtime.create_entity(super::super::entities::EntityKind::Item(number), classname)?;
    runtime.entities.get_mut(&id).unwrap().number = number;
    runtime.set_object_field(id, "origin", Value::Vector(origin));
    Ok(Value::Object(id))
}

fn register_death(registry: &mut NativeRegistry) {
    player_setters!(registry, player, world, client;
        "finishplayerdamage" => |args| {
            let now = players::now_ms(world);
            if slot(world, client)?
                .last_stand_until_ms
                .is_some_and(|until| now < until)
            {
                return Ok(Value::Undefined);
            }
            let id = ClientId(client);
            let attacker = maybe_player(world, args, 1);
            let inflictor_entity = players::damage_entity(world, args.first());
            let attacker_entity = players::damage_entity(world, args.get(1));
            let amount = int(args, 2)?;
            if args
                .get(8)
                .is_some_and(|value| matches!(value, Value::String(s) if s.as_ref() == "shield"))
            {
                return Ok(Value::Undefined);
            }
            let dir = match args.get(7) {
                Some(Value::Vector(v)) => Some(*v),
                _ => None,
            };
            let commit = world
                .round_script.current_hit
                .as_ref()
                .filter(|hit| hit.victim == id)
                .and_then(|hit| hit.commit);
            let tick = tick(world);
            let owed = || -> Vec<Value> {
                let at = |i: usize| args.get(i).cloned().unwrap_or(Value::Undefined);
                vec![
                    inflictor_entity.clone(),
                    attacker_entity.clone(),
                    at(2),
                    at(4),
                    at(5),
                    at(7),
                    at(8),
                    at(9),
                    Value::Int(0),
                ]
            };
            let finish = {
                let finish = script_player::finish_damage(world, id, amount, dir);
                if finish == script_player::Finish::Killed {
                    script_player::kill(world, tick, id, attacker, commit);
                }
                finish
            };
            match finish {
                script_player::Finish::Hurt => {}
                script_player::Finish::LastStand => {
                    slot(world, client)?.last_stand_until_ms = Some(now + 500);
                    players::owe(world, client, players::LAST_STAND, owed())
                }
                script_player::Finish::Killed => {
                    players::owe(world, client, players::KILLED, owed())
                }
            }
        },
        "suicide" => |_| {
            let tick = tick(world);
            players::suicide(world, tick, client);
        },
    );
    entity_methods!(registry, result;
        "laststandrevive" set => |world, receiver, _| @[id = client_of] {
            slot(world, id.0)?.last_stand_until_ms = None;
            script_player::revive(world, id);
        },
    );
    engine_fns!(registry, result;
        "obituary" set => |world, args| {
            let Some(victim) = maybe_player(world, args, 0) else {
                return Err("obituary victim is not a player".into());
            };
            let attacker = maybe_player(world, args, 1);
            let weapon = weapon_arg(world, args, 2)?;
            let weapon = attacker.map_or(weapon, |attacker| {
                players::bridged_weapon(world, attacker.0, weapon)
            });
            let means = string(args, 3)?;
            let tick = tick(world);
            script_player::obituary(world, tick, victim, attacker, weapon, &means);
        },
    );
    entity_methods!(registry, result;
        "cloneplayer" => |world, receiver, _| @[id = client_of] {
            let tick = tick(world);
            let Some(ps) = world.player(id).copied() else {
                return Ok(Value::Undefined);
            };
            let anim = world
                .player_anim_clip(ps.legs_anim)
                .map(|clip| Arc::<str>::from(clip.name.as_str()));
            let Some(slot) = script_player::clone_corpse(world, tick, id) else {
                return Ok(Value::Undefined);
            };
            let corpse = world.corpses().slots[usize::from(slot)];
            let generation = world
                .entity_kernel()
                .reserved_generation(corpse.entnum)
                .ok_or("cloned corpse has no reserved entity identity")?;
            let runtime = &mut world.round_script;
            let body = runtime.create_entity(
                super::super::entities::EntityKind::Corpse {
                    slot,
                    anim,
                    entnum: corpse.entnum,
                    generation,
                },
                "player_corpse",
            )?;
            runtime.entities.get_mut(&body).unwrap().number = corpse.entnum;
            runtime.set_object_field(body, "origin", Value::Vector(corpse.origin));
            runtime.set_object_field(body, "angles", Value::Vector(corpse.viewangles));
            Ok(Value::Object(body))
        },
        "getcorpseanim" => |world, receiver, _| {
            let name = corpse_anim(world, receiver)?.ok_or("the corpse has no death animation")?;
            Ok(Value::Animation {
                tree: PLAYER_ANIM_TREE.into(),
                name,
            })
        },
        "isragdoll" => |world, receiver, _| @[object = super::engine::entity_id] {
            Ok(Value::Int(i32::from(super::super::entities::is_ragdoll(
                world, object,
            ))))
        },
    );
    entity_methods!(registry, set;
        "startragdoll" => |world, receiver, _| corpse_anim(world, receiver)?,
    );
    engine_fns!(registry, result;
        "getanimlength" => |world, args| Ok(Value::Float(anim_clip(world, args, 0)?.duration())),
        "animhasnotetrack" => |world, args| {
            let clip = anim_clip(world, args, 0)?;
            let note = string(args, 1)?;
            Ok(Value::Int(
                clip.notifies
                    .iter()
                    .any(|n| n.name.eq_ignore_ascii_case(&note))
                    .into(),
            ))
        },
        "getnotetracktimes" => |world, args| {
            let clip = anim_clip(world, args, 0)?;
            let note = string(args, 1)?;
            let times: Vec<Value> = clip
                .notifies
                .iter()
                .filter(|n| n.name.eq_ignore_ascii_case(&note))
                .map(|n| Value::Float(n.time))
                .collect();
            new_array(world, times)
        },
    );
    entity_methods!(registry, result;
        "dropitem" => |world, receiver, args| @[id = client_of] {
            let weapon = player_weapon(world, id, args, 0)?;
            let tick = tick(world);
            match crate::item::drop_weapon(world, tick, id, weapon) {
                Some(number) => new_item_entity(world, number, "weapon_item"),
                None => Ok(Value::Undefined),
            }
        },
    );
    for name in ["dropscavengerbag", "dropscavengeritem"] {
        registry.register(Method, name, |world, receiver, args| {
            let id = client_of(world, receiver)?;
            let weapon = player_weapon(world, id, args, 0)?;
            let tick = tick(world);
            match crate::item::drop_scavenger_item(world, tick, id, weapon) {
                Some(number) => new_item_entity(world, number, SCAVENGER_ITEM_CLASS),
                None => Ok(Value::Undefined),
            }
        });
    }
    entity_methods!(registry, result;
        "itemweaponsetammo" set => |world, receiver, args| @[number = item_number] {
            if world.round_script.profile == asset_core::RuntimeProfile::Campaign {
                return super::super::weapons::items::set_ammo(world, number, args);
            }
            let clip = int(args, 0)?;
            let stock = int(args, 1)?;
            let clip_l = optional(args, 2, int)?;
            if let Some(item) = world.dropped_item_mut_by_number(number) {
                item.clip_r = clip.max(0);
                item.stock = stock.max(0);
                if let Some(clip_l) = clip_l {
                    item.clip_l = clip_l.max(0);
                }
            }
        },
    );
}

const OFFHAND_CLASSES: [&str; 6] = ["none", "frag", "smoke", "flash", "throwingknife", "other"];

fn offhand_class(name: &str) -> i32 {
    OFFHAND_CLASSES
        .iter()
        .skip(1)
        .position(|class| *class == name)
        .map_or(0, |i| i as i32 + 1)
}

fn offhand_class_of(world: &mut World, name: &str) -> i32 {
    match offhand_class(name) {
        0 => world
            .weapon_index_by_script_name(name)
            .and_then(|weapon| world.offhand_loadout_row(weapon))
            .map_or(0, |facts| facts.offhand_class),
        class => class,
    }
}

fn client_of(world: &World, receiver: &Value) -> Result<ClientId, String> {
    player(world, receiver).map(ClientId)
}

pub(crate) fn link_to(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    view: LinkView,
) -> Result<Value, String> {
    let client = player(world, receiver)?;
    let parent = super::engine::entity_id(world, arg(args, 0)?)?;
    if world.player(ClientId(client)).is_some_and(|ps| {
        let mask = playerstate_iw4::pm_flags::SCRIPT_NO_STAND
            | playerstate_iw4::pm_flags::SCRIPT_NO_CROUCH;
        ps.pm_flags & mask == mask
    }) {
        return Err("cannot link a player with standing and crouching disabled".into());
    }
    if world.round_script.player_client(parent) == Some(client) {
        return Err("cannot link an entity to itself".into());
    }
    let tag = match args.get(1) {
        None | Some(Value::Undefined) => None,
        Some(_) => Some(string(args, 1)?),
    }
    .filter(|tag| !tag.is_empty())
    .map(|tag| Arc::<str>::from(tag.to_ascii_lowercase()));
    let arc = |index| -> Result<f32, String> {
        Ok(optional(args, index, float)?
            .unwrap_or(180.0)
            .clamp(0.0, 180.0))
    };
    let clamp = (view != LinkView::Absolute && args.len() > 3)
        .then(|| -> Result<[f32; 4], String> { Ok([-arc(5)?, arc(6)?, -arc(3)?, arc(4)?]) })
        .transpose()?;
    let child = world
        .round_script
        .players
        .get(&client)
        .ok_or("player has disconnected")?
        .object;
    players::links::validate_parent(world, child, parent)?;
    let (base, axis) = players::link_parent_pose(world, parent, tag.as_deref())?;
    let reference = world
        .round_script
        .players
        .get(&client)
        .ok_or("player has disconnected")?
        .ground_reference
        .axis;
    let origin = world.player(ClientId(client)).map_or(base, |ps| ps.origin);
    let delta: [f32; 3] = std::array::from_fn(|i| origin[i] - base[i]);
    let local = if view == LinkView::WeaponDelta {
        [0.0; 3]
    } else {
        std::array::from_fn(|i| (0..3).map(|j| delta[j] * axis[i][j]).sum())
    };
    let use_tag_angles = optional(args, 7, int)?.is_some_and(|value| value != 0);
    let restore_view = (view == LinkView::WeaponDelta)
        .then(|| world.player(ClientId(client)).map(|ps| ps.viewangles))
        .flatten();
    let campaign = world.round_script.profile == asset_core::RuntimeProfile::Campaign;
    let view_fraction = optional(args, 2, float)?.unwrap_or(if campaign { 0.0 } else { 1.0 });
    if !view_fraction.is_finite() {
        return Err("player link view fraction must be finite".into());
    }
    players::link_player(
        world,
        client,
        PlayerLink {
            parent,
            tag,
            origin: local,
            angles: [0.0; 3],
            use_offset: !campaign,
            view,
            clamp,
            parent_axis: players::links::relative(axis, reference),
            view_fraction: view_fraction.clamp(0.0, 1.0),
            use_tag_angles,
            link_axis: if use_tag_angles {
                axis
            } else {
                math_iw4::angles_to_axis([0.0; 3])
            },
            restore_view,
            blend: None,
            clamp_transition: None,
        },
    );
    Ok(Value::Undefined)
}

fn flag(args: &[Value], index: usize) -> Result<bool, String> {
    Ok(optional(args, index, int)?.unwrap_or(1) != 0)
}

fn weapon_arg(world: &mut World, args: &[Value], index: usize) -> Result<u32, String> {
    let name = string(args, index)?;
    script_player::weapon_named(&world, &name)
}

fn campaign_weapon_activity(
    world: &mut World,
    receiver: &Value,
    melee: bool,
) -> Result<Value, String> {
    if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
        return Err("weapon-state query requires the campaign native contract".into());
    }
    let client = client_of(world, receiver)?;
    let active = world.player(client).is_some_and(|ps| {
        let is_melee = |state| {
            (weapon_iw4::WeaponState::MeleeInit as i32..=weapon_iw4::WeaponState::MeleeEnd as i32)
                .contains(&state)
        };
        if melee {
            is_melee(ps.weaponstate_primary)
        } else {
            [ps.weaponstate_primary, ps.weaponstate_secondary]
                .into_iter()
                .any(|state| {
                    is_melee(state)
                        || matches!(
                            weapon_iw4::WeaponState::from_i32(state),
                            Ok(weapon_iw4::WeaponState::Firing
                                | weapon_iw4::WeaponState::Rechambering)
                        )
                })
        }
    });
    Ok(Value::Int(active.into()))
}

fn ammo_fraction(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    maximum: bool,
) -> Result<Value, String> {
    if world.round_script.profile != asset_core::RuntimeProfile::Campaign {
        return Err("ammo fraction query requires the campaign native contract".into());
    }
    let client = client_of(world, receiver)?;
    let weapon = player_weapon(world, client, args, 0)?;
    if weapon == 0 {
        return Err("unknown weapon 'none'".into());
    }
    if !script_player::has_weapon(&world, client, weapon) {
        return Ok(Value::Float(1.0));
    }
    let facts = world
        .combat_facts_for(weapon)
        .ok_or("weapon ammunition facts are unavailable")?;
    let (amount, denominator) = if maximum && facts.clip_only {
        (
            script_player::ammo_clip(&world, client, weapon),
            facts.clip_size,
        )
    } else {
        (
            script_player::ammo_stock(&world, client, weapon),
            if maximum {
                facts.max_ammo
            } else {
                facts.start_ammo
            },
        )
    };
    Ok(Value::Float(if denominator < 1 {
        1.0
    } else if amount < 1 {
        0.0
    } else {
        amount as f32 / denominator as f32
    }))
}

fn player_weapon(
    world: &mut World,
    id: ClientId,
    args: &[Value],
    index: usize,
) -> Result<u32, String> {
    let weapon = weapon_arg(world, args, index)?;
    let native = players::bridged_weapon(world, id.0, weapon);
    if world
        .weapon_combat_row(native)
        .is_some_and(|facts| facts.weap_type == weapon_iw4::WEAPTYPE_SHIELD)
        && let Some(ps) = world.player(id)
        && !ps.weapons.contains(&(native as i32))
        && let Some(owned) = ps
            .weapons
            .iter()
            .copied()
            .filter_map(|weapon| u32::try_from(weapon).ok())
            .find(|weapon| {
                world
                    .weapon_combat_row(*weapon)
                    .is_some_and(|facts| facts.weap_type == weapon_iw4::WEAPTYPE_SHIELD)
            })
    {
        return Ok(owned);
    }
    Ok(native)
}

fn weapon_value(world: &mut World, weapon: u32) -> Value {
    Value::String(script_player::weapon_name(&world, weapon).into())
}

fn inventory_types(args: &[Value]) -> Result<script_player::WeaponList, String> {
    if args.is_empty() {
        return Err("expected inventory types; use getweaponslistall for all weapons".into());
    }
    let mut types = 0;
    for (index, value) in args.iter().enumerate() {
        let Value::String(name) = value else {
            return Err(format!(
                "parameter {} is not an inventory type string",
                index + 1
            ));
        };
        let kind = match name.as_ref() {
            "primary" => 0,
            "offhand" => 1,
            "item" => 2,
            "altmode" => 3,
            "exclusive" => 4,
            "scavenger" => 5,
            _ => return Err(format!("unknown weapon inventory type '{name}'")),
        };
        types |= 1 << kind;
    }
    Ok(script_player::WeaponList::InventoryTypes(types))
}

fn weapon_list_value(
    world: &mut World,
    id: ClientId,
    list: script_player::WeaponList,
) -> Result<Value, String> {
    world.player(id).ok_or("player has disconnected")?;
    let weapons = script_player::weapons(&world, id, list);
    let names = weapons
        .into_iter()
        .map(|weapon| {
            let weapon = players::script_weapon(world, id.0, weapon);
            weapon_value(world, weapon)
        })
        .collect();
    new_array(world, names)
}

fn controls(
    world: &mut World,
    receiver: &Value,
    set: impl FnOnce(&mut crate::match_state::ScriptControls),
) -> Result<Value, String> {
    let id = client_of(world, receiver)?;
    set(&mut world.client_meta_mut(id).controls);
    Ok(Value::Undefined)
}

fn allow_stance<const BIT: u32>(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
) -> Result<Value, String> {
    use playerstate_iw4::pm_flags;
    let id = client_of(world, receiver)?;
    let allow = int(args, 0)? != 0;
    let ps = world.player_mut(id).ok_or("player has not spawned")?;
    let flags = if allow {
        ps.pm_flags & !BIT
    } else {
        ps.pm_flags | BIT
    };
    if flags & pm_flags::SCRIPT_NO_STANCES == pm_flags::SCRIPT_NO_STANCES {
        return Err("cannot disable every player stance".into());
    }
    let linked_mask = pm_flags::SCRIPT_NO_STAND | pm_flags::SCRIPT_NO_CROUCH;
    if (ps.pm_type == playerstate_iw4::PM_TYPE_NORMAL_LINKED
        || ps.e_flags & playerstate_iw4::eflags::SP_LINKED_STANCE != 0)
        && flags & linked_mask == linked_mask
    {
        return Err("cannot disable standing and crouching for a linked player".into());
    }
    ps.pm_flags = flags;
    Ok(Value::Undefined)
}

fn register_body(registry: &mut NativeRegistry) {
    use playerstate_iw4::pm_flags;
    registry.register(
        Method,
        "allowstand",
        allow_stance::<{ pm_flags::SCRIPT_NO_STAND }>,
    );
    registry.register(
        Method,
        "allowcrouch",
        allow_stance::<{ pm_flags::SCRIPT_NO_CROUCH }>,
    );
    registry.register(
        Method,
        "allowprone",
        allow_stance::<{ pm_flags::SCRIPT_NO_PRONE }>,
    );
    entity_methods!(registry, result;
        "getplayerviewheight" => |world, receiver, _| @[id = client_of] {
            let ps = world.player(id).ok_or("player has not spawned")?;
            Ok(Value::Float(ps.view_height_current))
        },
        "spawn" set => |world, receiver, args| @[client = player] {
            let origin = vector(args, 0)?;
            let angles = vector(args, 1)?;
            let state = slot(world, client)?.sessionstate.clone();
            slot(world, client)?.last_stand_until_ms = None;
            let tick = world.step_request.as_ref().expect("step_request").tick;
            script_player::spawn(world, tick, ClientId(client), origin, angles, &state);
        },
        "freezecontrols" => |world, receiver, args| {
            let on = flag(args, 0)?;
            controls(world, receiver, |c| c.frozen = on)
        },
        "allowjump" => |world, receiver, args| {
            let on = flag(args, 0)?;
            controls(world, receiver, |c| c.jump_disabled = !on)
        },
        "canmantle" => |world, receiver, args| {
            if !args.is_empty() {
                return Err("CanMantle expects no arguments".into());
            }
            let id = client_of(world, receiver)?;
            Ok(Value::Int(
                crate::step::script_mantle(world, id, false)?.into(),
            ))
        },
    );
    entity_methods!(registry, set;
        "forcemantle" => |world, receiver, args| {
            if !args.is_empty() {
                return Err("ForceMantle expects no arguments".into());
            }
            let id = client_of(world, receiver)?;
            if !crate::step::script_mantle(world, id, true)? {
                return Err("player cannot mantle the current ledge".into());
            }
        },
    );
    macro_rules! allow_flags {
        ($($name:literal => |$args:ident| $allow:expr, $field:ident, $mask:expr, |$ps:ident| $blocked:expr);* $(;)?) => {$(
            registry.register(Method, $name, |world, receiver, $args| {
                let allow = $allow;
                let client = client_of(world, receiver)?;
                let $ps = world.player_mut(client).ok_or("player has not spawned")?;
                if allow {
                    $ps.$field &= !$mask;
                } else {
                    $ps.$field |= $mask;
                    $blocked;
                }
                Ok(Value::Undefined)
            });
        )*};
    }
    allow_flags!(
        "allowads" => |args| flag(args, 0)?, weap_flags, playerstate_iw4::weap_flags::NO_ADS, |ps| ();
        "allowmelee" => |args| int(args, 0)? != 0, pm_flags, pm_flags::SCRIPT_NO_MELEE, |ps| ();
        "allowlean" => |args| int(args, 0)? != 0, pm_flags, pm_flags::SCRIPT_NO_LEAN, |ps| ps.leanf = 0.;
        "allowsprint" => |args| flag(args, 0)?, pm_flags, pm_flags::SPRINT_BLOCKED, |ps| {
            movement_iw4::end_sprint(ps, &playerstate_iw4::UserCmd {
                server_time: ps.command_time,
                ..Default::default()
            });
        };
    );
    macro_rules! control {
        ($($name:literal => $field:ident = $value:literal),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, _| {
                controls(world, receiver, |c| c.$field = $value)
            });
        )*};
    }
    control!(
        "hideviewmodel" => viewmodel_hidden = true,
        "showviewmodel" => viewmodel_hidden = false,
        "disableweapons" => weapons_disabled = true,
        "enableweapons" => weapons_disabled = false,
        "disableoffhandweapons" => offhands_disabled = true,
        "enableoffhandweapons" => offhands_disabled = false,
        "disableweaponswitch" => switch_disabled = true,
        "enableweaponswitch" => switch_disabled = false,
        "disableusability" => usability_disabled = true,
        "enableusability" => usability_disabled = false,
    );
    macro_rules! frame_setters {
        ($($name:literal => $field:ident : $parser:ident),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                let id = client_of(world, receiver)?;
                let value = $parser(args, 0)?;
                if let Some(ps) = world.player_mut(id) {
                    ps.$field = value;
                }
                Ok(Value::Undefined)
            });
        )*};
    }
    frame_setters!("setmovespeedscale" => move_speed_scale_multiplier: float);
    entity_methods!(registry, result;
        "setnormalhealth" set => |world, receiver, args| @[id = client_of] {
            let fraction = float(args, 0)?.clamp(0.0, 1.0);
            if let Some(ps) = world.player_mut(id) {
                ps.health = ((ps.max_health as f32 * fraction) as i32).max(1);
            }
        },
    );
    macro_rules! frame_getter {
        ($name:literal, $kind:ident, $field:ident, $default:expr) => {
            registry.register(Method, $name, |world, receiver, _| {
                let id = client_of(world, receiver)?;
                Ok(Value::$kind(
                    world.player(id).map_or($default, |ps| ps.$field),
                ))
            });
        };
    }
    frame_getter!("getplayerangles", Vector, viewangles, [0.0; 3]);
    frame_setters!("setvelocity" => velocity: vector);
    entity_methods!(registry, result;
        "setplayerangles" set => |world, receiver, args| @[id = client_of] {
            let angles = vector(args, 0)?;
            if !angles.into_iter().all(f32::is_finite) {
                return Err("setplayerangles requires finite angles".into());
            }
            players::links::write_view(world, id.0, angles);
        },
        "getstance" => |world, receiver, _| @[id = client_of] Ok(Value::string(script_player::stance(&world, id))),
        "setstance" set => |world, receiver, args| @[id = client_of] {
            let stance = string(args, 0)?;
            if let Some(ps) = world.player_mut(id) {
                use playerstate_iw4::eflags::{DUCK, PRONE};
                ps.e_flags &= !(DUCK | PRONE);
                ps.e_flags |= match stance.as_str() {
                    "crouch" => DUCK,
                    "prone" => PRONE,
                    _ => 0,
                };
            }
        },
    );
    player_predicates!(registry;
        "isonground" => |ps| ps.ground_entity_num != playerstate_iw4::ENTITYNUM_NONE,
        "isonladder" => |ps| ps.pm_flags & playerstate_iw4::pm_flags::LADDER != 0,
        "ismantling" => |ps| ps.mantle_flags & playerstate_iw4::mantle_flags::ACTIVE != 0,
    );
    frame_getter!("playerads", Float, f_weapon_pos_frac, 0.0);
    macro_rules! button {
        ($($name:literal => $mask:expr),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, _| {
                let id = client_of(world, receiver)?;
                let held = script_player::buttons(world, id);
                Ok(Value::Int((held & ($mask) != 0).into()))
            });
        )*};
    }
    {
        use playerstate_iw4::buttons::*;
        button!(
            "attackbuttonpressed" => ATTACK,
            "usebuttonpressed" => USE | USE_RELOAD,
            "meleebuttonpressed" => MELEE_CHARGE,
            "fragbuttonpressed" => FRAG,
            "secondaryoffhandbuttonpressed" => SMOKE,
            "adsbuttonpressed" => ADS,
            "jumpbuttonpressed" => JUMP,
        );
    }
    entity_methods!(registry, result;
        "buttonpressed" => |world, receiver, args| @[id = client_of] {
            let key = string(args, 0)?.to_ascii_lowercase();
            let mask = crate::script::command_buttons(&key);
            let held = script_player::buttons(world, id);
            Ok(Value::Int((held & mask != 0).into()))
        },
        "playerlinkto" => |world, receiver, args| link_to(world, receiver, args, LinkView::Free),
        "playerlinktodelta" => |world, receiver, args| link_to(world, receiver, args, LinkView::Delta),
        "playerlinkweaponviewtodelta" => |world, receiver, args| link_to(world, receiver, args, LinkView::WeaponDelta),
        "playerlinktoabsolute" => |world, receiver, args| link_to(world, receiver, args, LinkView::Absolute),
    );
    player_setters!(registry, client_of, world, id;
        "setactionslot" => |args| {
            let index = int(args, 0)?;
            let slot = usize::try_from(index - 1)
                .ok()
                .filter(|slot| *slot < 4)
                .ok_or_else(|| format!("action slot {index} is out of range 1..4"))?;
            let kind = string(args, 1)?.to_ascii_lowercase();
            let (kind, param) = match kind.as_str() {
                "" | "none" => (0, 0),
                "weapon" => (1, weapon_arg(world, args, 2)? as i32),
                "altmode" => (2, 0),
                "nightvision" => (3, 0),
                other => return Err(format!("invalid action slot type '{other}'")),
            };
            if let Some(ps) = world.player_mut(id) {
                ps.action_slot_type[slot] = kind;
                ps.action_slot_param[slot] = param;
            }
        },
        "shellshock" => |args| {
            let name = string(args, 0)?.to_ascii_lowercase();
            let seconds = float(args, 1)?;
            if seconds < 0.0 {
                return Err(format!("shellshock duration {seconds} is negative"));
            }
            let index = *world
                .match_script.precached
                .get(&("shellshock", name.clone()))
                .ok_or_else(|| format!("shellshock '{name}' was not precached"))?;
            let shock = world
                .shock(&name)
                .cloned()
                .ok_or_else(|| format!("no shock file for shellshock '{name}'"))?;
            let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
            let Some(ps) = world.player_mut(id) else {
                return Ok(Value::Undefined);
            };
            ps.shellshock_index = index;
            ps.shellshock_time = now;
            ps.shellshock_duration = (seconds * 1000.0) as i32;
            let alive = ps.health > 0;
            if alive {
                ps.pm_flags |= playerstate_iw4::pm_flags::SHELLSHOCKED;
            }
            world.client_meta_mut(id).shellshock = Some(shock);
            if alive {
                crate::combat::apply_player_anim_event(world, id, 20);
            }
        },
        "stopshellshock" => |_| {
            if let Some(ps) = world.player_mut(id) {
                ps.shellshock_duration = 0;
                ps.pm_flags &= !playerstate_iw4::pm_flags::SHELLSHOCKED;
            }
        },
        "radarjamon" => |_| {
            if let Some(ps) = world.player_mut(id) {
                ps.e_flags |= playerstate_iw4::eflags::RADAR_JAM;
            }
        },
        "radarjamoff" => |_| {
            if let Some(ps) = world.player_mut(id) {
                ps.e_flags &= !playerstate_iw4::eflags::RADAR_JAM;
            }
        },
    );
}

fn shield_tag(args: &[Value], index: usize) -> Result<bool, String> {
    match string(args, index)?.as_str() {
        "tag_weapon_left" => Ok(false),
        "tag_shield_back" => Ok(true),
        tag => Err(format!("unsupported shield tag '{tag}'")),
    }
}

fn shield_weapon(frame: &World, id: ClientId, model: &str) -> Option<u32> {
    let attached = frame
        .client_meta(id)
        .and_then(|meta| meta.shield)
        .map(|shield| shield.weapon as i32);
    let owned = frame.player(id).map_or([0; 15], |ps| ps.weapons);
    frame.shield_weapon_for_model(model, attached.into_iter().chain(owned))
}

fn register_shield(registry: &mut NativeRegistry) {
    player_setters!(registry, client_of, world, id;
        "attachshieldmodel" => |args| {
            let model = string(args, 0)?;
            let on_back = shield_tag(args, 1)?;
            let weapon = shield_weapon(&world, id, &model)
                .ok_or_else(|| format!("shield model '{model}' unavailable"))?;
            world.client_meta_mut(id).shield = Some(crate::ShieldAttachment { weapon, on_back });
        },
        "moveshieldmodel" => |args| {
            let model = string(args, 0)?;
            let from = shield_tag(args, 1)?;
            let on_back = shield_tag(args, 2)?;
            let weapon = shield_weapon(&world, id, &model)
                .ok_or_else(|| format!("shield model '{model}' unavailable"))?;
            let attachment = &mut world.client_meta_mut(id).shield;
            if *attachment
                == Some(crate::ShieldAttachment {
                    weapon,
                    on_back: from,
                })
            {
                *attachment = Some(crate::ShieldAttachment { weapon, on_back });
            }
        },
        "detachshieldmodel" => |args| {
            let model = string(args, 0)?;
            let on_back = shield_tag(args, 1)?;
            let weapon = shield_weapon(&world, id, &model);
            let attachment = &mut world.client_meta_mut(id).shield;
            if attachment.is_some_and(|s| Some(s.weapon) == weapon && s.on_back == on_back) {
                *attachment = None;
            }
        },
    );
}

fn register_inventory(registry: &mut NativeRegistry) {
    engine_fns!(registry, result;
        "getweaponmodel" => |world, args| {
            let weapon = weapon_arg(world, args, 0)?;
            let model = world
                .weapon_world_model(weapon)
                .map_or("", |(model, _)| model);
            Ok(Value::String(model.into()))
        },
        "getweaponhidetags" => |world, args| {
            let weapon = weapon_arg(world, args, 0)?;
            let tags: Vec<Value> = world
                .weapon_world_model(weapon)
                .and_then(|(model, tags)| {
                    Some((
                        world
                            .model_capability(&model.to_ascii_lowercase())
                            .flatten()?,
                        tags,
                    ))
                })
                .map(|(model, tags)| {
                    tags.iter()
                        .filter(|tag| {
                            model
                                .pose
                                .bone_names
                                .iter()
                                .any(|bone| bone.eq_ignore_ascii_case(tag))
                        })
                        .map(|t| Value::String(t.as_str().into()))
                        .collect()
                })
                .unwrap_or(Vec::new());
            new_array(world, tags)
        },
    );
    entity_methods!(registry, result;
        "giveweapon" set => |world, receiver, args| @[id = client_of] {
            let named = weapon_arg(world, args, 0)?;
            let weapon = player_weapon(world, id, args, 0)?;
            let policy = crate::script::families::policy_for_world(world);
            let model =
                (policy.decode_weapon_model)(optional(args, policy.model_argument, int)?.unwrap_or(0));
            let model = if named != weapon {
                players::selected_camouflage(world, id.0, weapon).unwrap_or(model)
            } else {
                model
            };
            let akimbo = match policy.akimbo_argument {
                Some(index) => optional(args, index, int)?.unwrap_or(0) != 0,
                None => false,
            };
            script_player::give_weapon(world, id, weapon, akimbo)?;
            script_player::set_weapon_model(world, id, weapon, model);
            players::give_carried_insertion(world, id.0, receiver, named)?;
        },
    );
    macro_rules! weapon_setters {
        ($($name:literal => $operation:ident $( [$fallible:tt] )?),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                let id = client_of(world, receiver)?;
                let weapon = player_weapon(world, id, args, 0)?;
                script_player::$operation(world, id, weapon)$($fallible)?;
                Ok(Value::Undefined)
            });
        )*};
    }
    weapon_setters!("takeweapon" => take_weapon);
    player_setters!(registry, client_of, world, id;
        "takeallweapons" => |_| script_player::take_all_weapons(world, id),
    );
    entity_methods!(registry, result;
        "hasweapon" => |world, receiver, args| @[id = client_of] {
            let weapon = player_weapon(world, id, args, 0)?;
            Ok(Value::Int(
                script_player::has_weapon(&world, id, weapon).into(),
            ))
        },
    );
    weapon_setters!(
        "setspawnweapon" => set_spawn_weapon [?],
        "switchtoweapon" => switch_to_weapon,
        "switchtoweaponimmediate" => switch_to_weapon_immediate [?],
    );
    entity_methods!(registry, result;
        "getcurrentweaponclipammo" => |world, receiver, _| @[id = client_of] {
            let weapon = world.player(id).map_or(0, |ps| ps.weapon);
            Ok(Value::Int(script_player::ammo_clip(&world, id, weapon)))
        },
        "ismeleeing" => |world, receiver, _| campaign_weapon_activity(world, receiver, true),
        "isfiring" => |world, receiver, _| campaign_weapon_activity(world, receiver, false),
    );
    player_predicates!(registry;
        "isthrowinggrenade" => |ps| {
            (weapon_iw4::WeaponState::OffhandInit as i32..=weapon_iw4::WeaponState::OffhandEnd as i32)
                .contains(&ps.weaponstate_primary)
        },
        "isreloading" => |ps| {
            [ps.weaponstate_primary, ps.weaponstate_secondary].into_iter().any(|state| {
                weapon_iw4::WeaponState::from_i32(state).is_ok_and(|state| state.is_reload_family())
            })
        },
        "isswitchingweapon" => |ps| [ps.weaponstate_primary, ps.weaponstate_secondary].into_iter().any(super::super::weapons::is_changing_weapon),
        "isdualwielding" => |ps| weapon_iw4::num_hands_for_held(&ps.weapons, &ps.weapon_data, ps.weapon) != 0,
    );
    entity_methods!(registry, result;
        "nightvisionforceoff" set => |world, receiver, _| @[id = client_of] {
            world
                .player_mut(id)
                .ok_or("player has disconnected")?
                .weap_flags &= !playerstate_iw4::weap_flags::NIGHT_VISION;
        },
    );
    macro_rules! current_weapon {
        ($name:literal => $field:ident) => {
            registry.register(Method, $name, |world, receiver, _| {
                let id = client_of(world, receiver)?;
                let weapon = world.player(id).map_or(0, |ps| ps.$field);
                let weapon = players::script_weapon(world, id.0, weapon);
                Ok(weapon_value(world, weapon))
            });
        };
    }
    current_weapon!("getcurrentweapon" => weapon);
    entity_methods!(registry, result;
        "getcurrentoffhand" => |world, receiver, _| @[id = client_of] {
            let weapon = world
                .player(id)
                .ok_or("player has disconnected")?
                .off_hand_index;
            let weapon = u32::try_from(weapon).unwrap_or(0);
            let weapon = players::script_weapon(world, id.0, weapon);
            Ok(weapon_value(world, weapon))
        },
    );
    current_weapon!("getcurrentprimaryweapon" => weapon_primary);
    macro_rules! weapon_list {
        ($($name:literal => $list:ident),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, _| {
                let id = client_of(world, receiver)?;
                let list = script_player::WeaponList::$list;
                weapon_list_value(world, id, list)
            });
        )*};
    }
    weapon_list!(
        "getweaponslistall" => All,
        "getweaponslistprimaries" => Primaries,
        "getweaponslistoffhands" => Offhands,
        "getweaponslistitems" => Items,
        "getweaponslistexclusives" => Exclusives,
    );
    player_methods!(registry, client_of, world, id;
        "getweaponslist" => |args| weapon_list_value(world, id, inventory_types(args)?),
        "getweaponammoclip" => |args| {
            let weapon = player_weapon(world, id, args, 0)?;
            Ok(Value::Int(script_player::ammo_clip(
                &world,
                id,
                weapon,
            )))
        },
    );
    entity_methods!(registry, result;
        "getfractionstartammo" => |world, receiver, args| ammo_fraction(world, receiver, args, false),
        "getfractionmaxammo" => |world, receiver, args| ammo_fraction(world, receiver, args, true),
    );
    player_methods!(registry, client_of, world, id;
        "getammocount" => |args| {
            let weapon = player_weapon(world, id, args, 0)?;
            Ok(Value::Int(
                script_player::ammo_clip(&world, id, weapon)
                    + script_player::ammo_stock(&world, id, weapon),
            ))
        },
        "ischangingweapon" => |_| {
            let state = world
                .player(id)
                .map_or(0, |ps| ps.weaponstate_primary);
            Ok(Value::Int(
                super::super::weapons::is_changing_weapon(state).into(),
            ))
        },
        "getweaponammostock" => |args| {
            let weapon = player_weapon(world, id, args, 0)?;
            Ok(Value::Int(script_player::ammo_stock(
                &world,
                id,
                weapon,
            )))
        },
    );
    macro_rules! ammo_setters {
        ($($name:literal => $operation:ident),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                let id = client_of(world, receiver)?;
                let weapon = player_weapon(world, id, args, 0)?;
                let count = int(args, 1)?;
                script_player::$operation(world, id, weapon, count);
                Ok(Value::Undefined)
            });
        )*};
    }
    ammo_setters!(
        "setweaponammoclip" => set_ammo_clip,
        "setweaponammostock" => set_ammo_stock,
    );
    weapon_setters!(
        "givemaxammo" => give_max_ammo,
        "givestartammo" => give_start_ammo,
    );
    entity_methods!(registry, result;
        "anyammoforweaponmodes" => |world, receiver, args| @[id = client_of] {
            let weapon = player_weapon(world, id, args, 0)?;
            let any = script_player::ammo_clip(&world, id, weapon) > 0
                || script_player::ammo_stock(&world, id, weapon) > 0;
            Ok(Value::Int(any.into()))
        },
    );
    player_setters!(registry, player, world, client;
        "setperk" => |args| {
            let name: Arc<str> = string(args, 0)?.into();
            script_player::set_perk(
                world,
                ClientId(client),
                &name,
                true,
            );
            if let Some((index, code)) = perk_slot_code(world, &name)
                && let Some(ps) = world.player_mut(ClientId(client))
            {
                ps.perk_slots[index] = code;
            }
            slot(world, client)?.perks.insert(name);
        },
        "unsetperk" => |args| {
            let name: Arc<str> = string(args, 0)?.into();
            script_player::set_perk(
                world,
                ClientId(client),
                &name,
                false,
            );
            if let Some((index, code)) = perk_slot_code(world, &name)
                && let Some(ps) = world.player_mut(ClientId(client))
                && ps.perk_slots[index] == code
            {
                ps.perk_slots[index] = 0;
            }
            slot(world, client)?.perks.remove(&name);
        },
    );
    entity_methods!(registry, result;
        "hasperk" => |world, receiver, args| @[client = player] {
            let name = string(args, 0)?;
            Ok(Value::Int(
                slot(world, client)?.perks.contains(name.as_str()).into(),
            ))
        },
        "clearperks" set => |world, receiver, _| @[client = player] {
            script_player::clear_perks(world, ClientId(client));
            slot(world, client)?.perks.clear();
        },
    );
    macro_rules! offhand_class {
        ($($name:literal => $field:ident),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                let id = client_of(world, receiver)?;
                let mut class = offhand_class_of(world, &string(args, 0)?);
                if let Some(bridge) = world.match_script.weapon_bridge.get(&id.0).cloned() {
                    if let Some(native_class) = bridge.iter().find_map(|(stand_in, native)| {
                        let source = world.equipment_facts_for(*stand_in)?;
                        let target = world.equipment_facts_for(*native)?;
                        (source.offhand_class == class).then_some(target.offhand_class)
                    }) {
                        class = native_class;
                    }
                }
                if let Some(ps) = world.player_mut(id) {
                    ps.$field = class;
                }
                let name = OFFHAND_CLASSES.get(class as usize).copied().unwrap_or("none");
                Ok(Value::string(name))
            });
        )*};
    }
    offhand_class!(
        "setoffhandprimaryclass" => offhand_primary,
        "setoffhandsecondaryclass" => offhand_secondary,
        "switchtooffhand" => offhand_primary,
    );
    entity_methods!(registry, result;
        "getoffhandprimaryclass" => |world, receiver, _| @[id = client_of] {
            let class = world.player(id).map_or(0, |ps| ps.offhand_primary);
            Ok(Value::string(
                OFFHAND_CLASSES
                    .get(class as usize)
                    .copied()
                    .unwrap_or("none"),
            ))
        },
        "getoffhandsecondaryclass" => |world, receiver, _| @[id = client_of] {
            let class = world.player(id).map_or(0, |ps| ps.offhand_secondary);
            Ok(Value::string(match class {
                2 => "smoke",
                3 => "flash",
                _ => "none",
            }))
        },
    );
}
