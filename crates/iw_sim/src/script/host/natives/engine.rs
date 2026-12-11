use super::super::args::{arg, float, int, kind, optional, string, vector};
use super::super::arrays::{array_values, new_array};
use super::super::entities::{EntityKind, ScriptEntity};
use super::super::mechanics::{Motion, MotionPath};
use super::super::model_state::player_appearance;
use super::super::players;
use super::super::presence;
use super::super::triggers;
use super::iw4::precache;
use crate::SimWorld as World;
use crate::bullet_collision::{
    MASK_PLAYER_SOLID, MASK_SHOT, PLAYER_MAXS, PLAYER_MINS, TraceOutcome,
};
use crate::script::host::registry::{engine_fns, entity_methods};
use crate::script::{Arc, ArrayKey, Namespace, NativeRegistry, RoundScript, Value};
use crate::vec3::{add, cross, distance_sq, dot, lerp, scale, sub};

const ZERO: [f32; 3] = [0.0; 3];
const MASK_SIGHT_FULL: u32 = 0x0280_d803;
const MASK_SIGHT_REDUCED: u32 = 0x0080_1803;
const MASK_GROUND_POSITION: u32 = 0x0082_0015;
const DEFAULT_GROUND_SEARCH_DEPTH: f32 = 1000.0;
const MIN_GROUND_SEARCH_LIFT: f32 = 64.0;

fn runtime(world: &mut World) -> &mut RoundScript {
    &mut world.round_script
}

fn now_ms(world: &World) -> i64 {
    world
        .step_request
        .as_ref()
        .map_or(0, |r| i64::from(r.tick.0) * i64::from(crate::MATCH_TICK_MS))
}

fn transpose(m: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    std::array::from_fn(|row| std::array::from_fn(|col| m[col][row]))
}

fn describe(value: &Value) -> &'static str {
    match value {
        Value::Object(_) => "not an entity",
        other => kind(other),
    }
}

pub fn entity_id(world: &World, value: &Value) -> Result<u64, String> {
    match world.round_script.entity(value) {
        Some((id, e)) if e.kind != EntityKind::HudElem => Ok(id),
        Some(_) => Err("hud element is not an entity".into()),
        None => Err(format!("{} is not an entity", describe(value))),
    }
}

fn with_entity(
    world: &mut World,
    receiver: &Value,
    change: impl FnOnce(&mut ScriptEntity),
) -> Result<Value, String> {
    let id = entity_id(world, receiver)?;
    change(runtime(world).entities.get_mut(&id).unwrap());
    Ok(Value::Undefined)
}

fn vector_field(world: &mut World, id: u64, name: &str) -> [f32; 3] {
    match players::entity_field(world, id, name) {
        Value::Vector(v) => v,
        _ => ZERO,
    }
}

pub(crate) fn origin_of(world: &mut World, value: &Value) -> Result<[f32; 3], String> {
    match value {
        Value::Object(id) if world.round_script.live(id) => Ok(vector_field(world, *id, "origin")),
        Value::Vector(v) => Ok(*v),
        other => Err(format!("{} has no origin", describe(other))),
    }
}

pub(crate) fn keyed_array(world: &mut World, pairs: Vec<(&str, Value)>) -> Result<Value, String> {
    let runtime = runtime(world);
    let id = runtime.vm.next_object;
    runtime.vm.next_object = id.checked_add(1).ok_or("object identifier exhausted")?;
    runtime.vm.arrays.insert(
        id,
        pairs
            .into_iter()
            .map(|(k, v)| (ArrayKey::String(k.into()), v))
            .collect(),
    );
    Ok(Value::Array(id))
}

pub(crate) fn trace(
    world: &mut World,
    start: [f32; 3],
    end: [f32; 3],
    mins: [f32; 3],
    maxs: [f32; 3],
    mask: u32,
) -> clipmap_iw4::trace::Trace {
    presence::settled(world).trace_world(start, end, mins, maxs, mask)
}

const SIGHT_CONE_MASK: u32 = 0x0801;
const DAMAGE_CONE_MASK: u32 = 0x0080_2011;

fn shot_mask(args: &[Value]) -> Result<u32, String> {
    Ok(if int(args, 2)? != 0 {
        MASK_SHOT
    } else {
        MASK_SHOT & !crate::bullet_collision::CONTENTS_BODY
    })
}

#[derive(Clone, Copy, Default)]
pub(crate) struct TraceIgnore {
    pub client: Option<crate::ClientId>,
    pub other_client: Option<crate::ClientId>,
    pub model: Option<crate::ScriptModelId>,
}

impl TraceIgnore {
    pub(crate) fn with(mut self, other: TraceIgnore) -> Self {
        self.other_client = other.client;
        self.model = self.model.or(other.model);
        self
    }
}

pub(crate) fn trace_ignore(world: &World, value: Option<&Value>) -> TraceIgnore {
    let runtime = &world.round_script;
    let Some(value) = value else {
        return TraceIgnore::default();
    };
    if let Some(client) = runtime.player_client_of(value) {
        return TraceIgnore {
            client: Some(crate::ClientId(client)),
            ..Default::default()
        };
    }
    TraceIgnore {
        model: runtime.entity(value).and_then(|(_, e)| e.presence),
        ..Default::default()
    }
}

pub(crate) fn entity_trace(
    world: &mut World,
    start: [f32; 3],
    end: [f32; 3],
    mask: u32,
    ignore: TraceIgnore,
) -> TraceOutcome {
    presence::settled(world).current_sensor_trace(crate::bullet_collision::BulletTraceQuery {
        start,
        end,
        mask,
        ignore: ignore.client,
        ignore_hit: ignore.other_client,
        ignore_model: ignore.model,
    })
}

fn surface_name(collider: crate::bullet_collision::ColliderId) -> &'static str {
    use crate::bullet_collision::ColliderId;
    let flags = match collider {
        ColliderId::World { surface_flags, .. }
        | ColliderId::EntityDObjBone { surface_flags, .. }
        | ColliderId::EntityLinkedBrush { surface_flags, .. } => surface_flags,
        ColliderId::Player { .. } | ColliderId::EntityBody { .. } => return "flesh",
    };
    weapon_iw4::SURFACE_TYPE_NAMES
        .get(clipmap_iw4::trace::surface_type_from_flags(flags) as usize)
        .copied()
        .unwrap_or("default")
}

pub(crate) fn collider_entity(
    world: &World,
    collider: crate::bullet_collision::ColliderId,
) -> Value {
    use crate::bullet_collision::ColliderId;
    let runtime = &world.round_script;
    let found = match collider {
        ColliderId::World { .. } => None,
        ColliderId::Player { client, .. } => runtime.players.get(&client.0).map(|s| s.object),
        ColliderId::EntityDObjBone { owner, .. }
        | ColliderId::EntityLinkedBrush { owner, .. }
        | ColliderId::EntityBody { owner } => {
            let model = owner.script_model();
            runtime
                .entities
                .iter()
                .find(|(_, e)| e.presence.is_some() && e.presence == model)
                .map(|(id, _)| *id)
        }
    };
    found.map_or(Value::Undefined, Value::Object)
}

fn cone_trace(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    mask: u32,
) -> Result<Value, String> {
    let origin = vector(args, 0)?;
    let id = entity_id(world, receiver)?;
    let ignore = trace_ignore(world, Some(receiver)).with(trace_ignore(world, args.get(1)));
    let target = vector_field(world, id, "origin");
    let player = runtime(world).player_client(id);
    let (center, right, up) = match player {
        Some(client) => {
            let eye_height = world
                .player(crate::ClientId(client))
                .map_or(0.0, |ps| ps.view_height_current);
            let forward = normalize([origin[0] - target[0], origin[1] - target[1], 0.0]);
            (
                add(target, [0.0, 0.0, eye_height * 0.5]),
                [-forward[1] * 15.0, forward[0] * 15.0, 0.0],
                [0.0, 0.0, eye_height * 0.5],
            )
        }
        None => {
            let (mins, maxs) = triggers::entity_bounds(world, id);
            let center = add(target, scale(add(mins, maxs), 0.5));
            let corner = scale(sub(maxs, mins), 0.5);
            let v = normalize(sub(origin, center));
            let side = normalize([-v[1], v[0], 0.0]);
            let up = cross(v, side);
            let right_radius = (corner[0] * side[0]).abs() + (corner[1] * side[1]).abs();
            let up_radius: f32 = (0..3).map(|i| (corner[i] * up[i]).abs()).sum();
            (center, scale(side, right_radius), scale(up, up_radius))
        }
    };
    let points = [
        center,
        add(add(center, right), up),
        add(sub(center, right), up),
        sub(add(center, right), up),
        sub(sub(center, right), up),
    ];
    let hits = points
        .iter()
        .filter(|point| {
            matches!(
                entity_trace(world, origin, **point, mask, ignore),
                TraceOutcome::Miss { .. }
            )
        })
        .count();
    Ok(Value::Float(match (player, hits) {
        (_, 0) => 0.0,
        (Some(_), hits) => (hits as f32 / 3.0).min(1.0),
        (None, _) => 1.0,
    }))
}

fn normalize(v: [f32; 3]) -> [f32; 3] {
    let len = dot(v, v).sqrt();
    if len > 0.0 { scale(v, 1.0 / len) } else { ZERO }
}

fn trace_passed(world: &mut World, start: [f32; 3], end: [f32; 3], mask: u32) -> bool {
    let t = trace(world, start, end, ZERO, ZERO, mask);
    t.fraction >= 1.0 && t.startsolid == 0
}

#[derive(Clone, Copy)]
enum QueryScope {
    Entities,
    VehicleNodes,
}

impl QueryScope {
    fn contains(self, entity: &ScriptEntity) -> bool {
        match self {
            Self::Entities => !matches!(
                entity.kind,
                EntityKind::HudElem | EntityKind::VehicleNode | EntityKind::Fx
            ),
            Self::VehicleNodes => entity.kind == EntityKind::VehicleNode,
        }
    }
}

fn matching_entities(
    world: &mut World,
    args: &[Value],
    scope: QueryScope,
) -> Result<Vec<u64>, String> {
    let value = string(args, 0)?;
    let key = string(args, 1)?.to_ascii_lowercase();
    let runtime = runtime(world);
    let field = runtime.symbol(&key);
    let runtime = &*runtime;
    Ok(runtime
        .entities
        .iter()
        .filter(|(_, e)| scope.contains(e))
        .map(|(id, _)| *id)
        .filter(|id| {
            matches!(
                runtime.vm.objects.get(id).and_then(|f| f.get(&field)),
                Some(Value::String(s)) if **s == *value
            )
        })
        .collect())
}

fn single(ids: Vec<u64>, what: &str) -> Result<Value, String> {
    match ids.as_slice() {
        [] => Ok(Value::Undefined),
        [id] => Ok(Value::Object(*id)),
        _ => Err(format!("{what} used with more than one entity")),
    }
}

fn objects(world: &mut World, ids: Vec<u64>) -> Result<Value, String> {
    new_array(world, ids.into_iter().map(Value::Object).collect())
}

fn seconds_ms(seconds: f32) -> Result<i64, String> {
    if seconds <= 0.0 || seconds.is_nan() {
        return Err("total time must be positive".into());
    }
    Ok((seconds * 1000.0).round().max(1.0) as i64)
}

fn start_motion(
    world: &mut World,
    receiver: &Value,
    field: &'static str,
    path: MotionPath,
    duration_ms: i64,
    done: &'static str,
) -> Result<Value, String> {
    let start_ms = now_ms(world);
    let object = entity_id(world, receiver)?;
    if field == "origin" && world.mechanics.sliding(object) {
        return Err("stop slide movement before starting an origin move".into());
    }
    world.mechanics.start(
        object,
        Motion {
            field,
            path,
            start_ms,
            duration_ms,
            done,
        },
    );
    Ok(Value::Undefined)
}

fn ramp(args: &[Value], time: f32, from: [f32; 3], to: [f32; 3]) -> Result<MotionPath, String> {
    let accel = optional(args, 2, float)?.unwrap_or(0.0);
    let decel = optional(args, 3, float)?.unwrap_or(0.0);
    if accel < 0.0 || decel < 0.0 {
        return Err("accel and decel time must not be negative".into());
    }
    if accel + decel > time {
        return Err("accel time plus decel time is greater than total time".into());
    }
    Ok(MotionPath::Linear {
        from,
        to,
        accel,
        decel,
    })
}

fn start_ramp(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    field: &'static str,
    time: f32,
    duration: i64,
    endpoints: ([f32; 3], [f32; 3]),
) -> Result<Value, String> {
    let (from, to) = endpoints;
    let done = if field == "origin" {
        "movedone"
    } else {
        "rotatedone"
    };
    start_motion(
        world,
        receiver,
        field,
        ramp(args, time, from, to)?,
        duration,
        done,
    )
}

fn move_axis(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    axis: usize,
) -> Result<Value, String> {
    if !(2..=4).contains(&args.len()) {
        return Err(
            "axis move expects distance, seconds and optional acceleration/deceleration".into(),
        );
    }
    let delta = float(args, 0)?;
    let time = float(args, 1)?;
    let accel = optional(args, 2, float)?.unwrap_or(0.0);
    let decel = optional(args, 3, float)?.unwrap_or(0.0);
    if !delta.is_finite() || !time.is_finite() || !accel.is_finite() || !decel.is_finite() {
        return Err("axis move parameters must be finite".into());
    }
    let duration = seconds_ms(time)?;
    let id = entity_id(world, receiver)?;
    if world.round_script.player_client(id).is_some() {
        return Err("axis moves require a non-player entity".into());
    }
    let from = vector_field(world, id, "origin");
    let mut to = from;
    to[axis] += delta;
    if from.iter().chain(to.iter()).any(|v| !v.is_finite()) {
        return Err("axis move pose must be finite".into());
    }
    start_ramp(world, receiver, args, "origin", time, duration, (from, to))
}

fn rotate_by(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    axis: usize,
) -> Result<Value, String> {
    let delta = float(args, 0)?;
    let time = float(args, 1)?;
    let duration = seconds_ms(time)?;
    let id = entity_id(world, receiver)?;
    let from = vector_field(world, id, "angles");
    let mut to = from;
    to[axis] += delta;
    start_ramp(world, receiver, args, "angles", time, duration, (from, to))
}

fn add_angle(
    world: &mut World,
    receiver: &Value,
    args: &[Value],
    axis: usize,
) -> Result<Value, String> {
    let delta = float(args, 0)?;
    let id = entity_id(world, receiver)?;
    let mut angles = vector_field(world, id, "angles");
    angles[axis] += delta;
    runtime(world).set_object_field(id, "angles", Value::Vector(angles));
    Ok(Value::Undefined)
}

fn name(world: &World, id: i32) -> Result<String, String> {
    world
        .match_script
        .precached
        .iter()
        .find(|((kind, _), index)| *kind == "fx" && **index == id)
        .map(|((_, name), _)| name.clone())
        .ok_or_else(|| format!("effect id {id} was not loaded"))
}

fn fx_on_tag(
    world: &mut World,
    args: &[Value],
    kind: entity_iw4::EntityEventKind,
) -> Result<Value, String> {
    let name = name(world, int(args, 0)?)?;
    let entity = arg(args, 1)?.clone();
    let tag = string(args, 2)?;
    let presence = runtime(world).presence_of(&entity);
    let fallback = (origin_of(world, &entity)?, [0.0, 0.0, 1.0]);
    let frame = presence::settled(world);
    let number = presence.and_then(|id| frame.gentity_number(id));
    let content = frame.content();
    let owner = asset_core::world_frame::SimPoint::from_slab(fallback.0).world();
    let dobj = presence.and_then(|id| {
        frame
            .entity_collision_capabilities()
            .iter()
            .find(|row| row.owner.script_model() == Some(id))?
            .dobj
            .as_ref()
            .map(|dobj| {
                let pose = dobj
                    .tag_world_matrix(&tag)
                    .and_then(|pose| content.scene_model_transform(owner, pose))
                    .map(|pose| {
                        (
                            pose.w_axis.truncate().to_array(),
                            pose.x_axis.truncate().normalize_or_zero().to_array(),
                        )
                    });
                (dobj.tag_bone(&tag), pose)
            })
    });
    let (bone, pose) = dobj.unwrap_or((None, None));
    let (origin, direction) = pose.unwrap_or(fallback);
    let index = frame.effect_name_index(&name);
    match (number, bone.and_then(|bone| i32::try_from(bone).ok())) {
        (Some(number), Some(bone)) => {
            let tick = world.step_request.as_ref().expect("step_request").tick;
            world.push_entity_event(
                tick,
                crate::EventAudience::All,
                kind,
                crate::EntityEventPayload {
                    number,
                    event_parm: i32::from(index) | bone << 8,
                    origin,
                    direction,
                    ..Default::default()
                },
            );
        }
        _ if kind == entity_iw4::EntityEventKind::PLAY_FX_ON_TAG => world_event(
            world,
            entity_iw4::EntityEventKind::PLAY_FX,
            index,
            origin,
            direction,
        ),
        _ => {}
    }
    Ok(Value::Undefined)
}

fn world_event(
    world: &mut World,
    kind: entity_iw4::EntityEventKind,
    index: u8,
    origin: [f32; 3],
    direction: [f32; 3],
) {
    let tick = world.step_request.as_ref().expect("step_request").tick;
    world.push_entity_event(
        tick,
        crate::EventAudience::All,
        kind,
        crate::EntityEventPayload {
            number: i32::from(clipmap_iw4::trace::ENTITYNUM_WORLD),
            event_parm: i32::from(index),
            origin,
            direction,
            ..Default::default()
        },
    );
}

pub(crate) fn sound_to(
    world: &mut World,
    audience: crate::EventAudience,
    alias: &str,
    number: i32,
    origin: [f32; 3],
) {
    let tick = world.step_request.as_ref().expect("step_request").tick;
    let index = world.sound_alias_index(alias);
    world.push_entity_event(
        tick,
        audience,
        entity_iw4::EntityEventKind::SOUND_ALIAS,
        crate::EntityEventPayload {
            number,
            event_parm: i32::from(index),
            origin,
            ..Default::default()
        },
    );
}

fn team_clients(world: &mut World, team: &str, except: Option<u32>) -> Vec<crate::ClientId> {
    let team = match team {
        "axis" => entity_iw4::TEAM_AXIS,
        "allies" => entity_iw4::TEAM_ALLIES,
        "spectator" => entity_iw4::TEAM_SPECTATOR,
        _ => return Vec::new(),
    };
    world
        .client_ids_sorted()
        .into_iter()
        .filter(|id| Some(id.0) != except)
        .filter(|id| {
            world
                .client_meta(*id)
                .is_some_and(|m| m.client_state_team == team)
        })
        .collect()
}

pub fn play_sound_at(world: &mut World, origin: [f32; 3], alias: &str) -> Result<(), String> {
    if world.script_sound_is_looping(alias)? {
        return Err("cannot play a looping alias as a one-shot sound".into());
    }
    let index = world.sound_alias_index(alias);
    if index == 0 {
        return Err("sound alias configstring table is full".into());
    }
    world_event(
        world,
        entity_iw4::EntityEventKind::SOUND_ALIAS,
        index,
        origin,
        ZERO,
    );
    Ok(())
}

fn radius_damage(
    world: &mut World,
    inflictor: Option<crate::ScriptModelId>,
    args: &[Value],
) -> Result<Value, String> {
    let origin = vector(args, 0)?;
    let radius = float(args, 1)?;
    let max = float(args, 2)?;
    let min = float(args, 3)?;
    let attacker = match args.get(4) {
        Some(Value::Object(id)) => runtime(world).player_client(*id).map(crate::ClientId),
        _ => None,
    };
    let means = optional(args, 5, string)?
        .map(|name| super::super::entity_damage::means_named(&name))
        .transpose()?
        .unwrap_or("MOD_EXPLOSIVE");
    let weapon = match optional(args, 6, string)? {
        Some(name) if name != "none" => crate::script_player::weapon_named(&world, &name)?,
        _ => 0,
    };
    runtime(world)
        .blasts
        .push(super::super::entity_damage::ScriptBlast {
            origin,
            radius,
            max,
            min,
            attacker,
            inflictor,
            means,
            weapon,
        });
    Ok(Value::Undefined)
}

fn team_key(args: &[Value]) -> Result<String, String> {
    let team = string(args, 0)?;
    match team.as_str() {
        "allies" | "axis" | "free" | "spectator" | "none" | "neutral" => Ok(team),
        other => Err(format!("'{other}' is an illegal team string")),
    }
}

fn bind_match_data(
    world: &mut World,
    scope: super::super::match_data::Scope,
    args: &[Value],
) -> Result<Value, String> {
    if args.len() != 1 {
        return Err("match data definition takes one schema name".into());
    }
    let name = string(args, 0)?.replace('\\', "/").to_ascii_lowercase();
    let schema = world
        .persistent_data
        .schemas()
        .get(&name)
        .cloned()
        .ok_or_else(|| format!("match data schema '{name}' is not installed"))?;
    world
        .match_script
        .match_data
        .bind(scope, Arc::clone(&schema))?;
    let definition = &schema.definitions[0];
    diag::info!(
        Sim,
        "match data schema bound: name={name} version={} checksum={} bytes={}",
        definition.version,
        definition.checksum,
        definition.size
    );
    Ok(Value::Undefined)
}

fn weapon_facts(
    world: &mut World,
    args: &[Value],
) -> Result<weapon_iw4::WeaponCombatFacts, String> {
    let name = string(args, 0)?;
    if name == "none" || name.is_empty() {
        return Ok(Default::default());
    }
    let index = world
        .weapon_index_by_script_name(&name)
        .ok_or_else(|| format!("unknown weapon '{name}'"))?;
    Ok(world
        .weapon_combat_row(index)
        .unwrap_or_else(weapon_iw4::WeaponCombatFacts::default))
}

const WEAPON_TYPES: &[&str] = &["bullet", "grenade", "projectile", "riotshield"];
const WEAPON_CLASSES: &[&str] = &[
    "rifle",
    "sniper",
    "mg",
    "smg",
    "spread",
    "pistol",
    "grenade",
    "rocketlauncher",
    "turret",
    "throwingknife",
    "non-player",
    "item",
];
const INVENTORY_TYPES: &[&str] = &[
    "primary",
    "offhand",
    "item",
    "altmode",
    "exclusive",
    "scavenger",
];

fn enum_name(names: &[&str], index: i32) -> Value {
    Value::string(
        names
            .get(index.max(0) as usize)
            .copied()
            .unwrap_or(names[0]),
    )
}

fn signal(world: &mut World, name: &str) -> Result<Value, String> {
    runtime(world).vm.signals.push(name.into());
    Ok(Value::Undefined)
}

pub(crate) fn register(registry: &mut NativeRegistry) {
    register_entities(registry);
    register_placement(registry);
    register_appearance(registry);
    register_motion(registry);
    register_attachments(registry);
    register_sound_and_fx(registry);
    register_glass(registry);
    register_entity_state(registry);
    super::super::hud::register(registry);
    register_traces(registry);
    register_match(registry);
    register_level(registry);
    register_weapon_facts(registry);
    register_damage(registry);
    register_refused(registry);
}

fn register_entities(registry: &mut NativeRegistry) {
    use Namespace::Function;

    macro_rules! single_entity {
        ($name:literal, $scope:ident) => {
            registry.register(Function, $name, |world, _, args| {
                single(matching_entities(world, args, QueryScope::$scope)?, $name)
            });
        };
    }
    single_entity!("getent", Entities);
    engine_fns!(registry, result;
        "getentarray" => |world, args| {
            let ids = if args.is_empty() {
                let runtime = &world.round_script;
                runtime
                    .entities
                    .iter()
                    .filter(|(_, e)| QueryScope::Entities.contains(e))
                    .map(|(id, _)| *id)
                    .collect()
            } else {
                matching_entities(world, args, QueryScope::Entities)?
            };
            objects(world, ids)
        },
    );
    single_entity!("getvehiclenode", VehicleNodes);
    engine_fns!(registry, result;
        "getvehiclenodearray" => |world, args| {
            let ids = matching_entities(world, args, QueryScope::VehicleNodes)?;
            objects(world, ids)
        },
        "isspawner" => |world, args| {
            let value = arg(args, 0)?;
            let runtime = &world.round_script;
            let spawner = runtime.entity(value).is_some_and(|(id, entity)| {
                runtime.spawners.contains_key(&id) || entity.kind == EntityKind::VehicleSpawner
            });
            Ok(Value::Int(i32::from(spawner)))
        },
        "getteamplayersalive" => |world, args| {
            let team = team_key(args)?;
            Ok(Value::Int(players::alive_on_team(world, &team)))
        },
        "isplayer" => |world, args| {
            let value = arg(args, 0)?;
            let player = matches!(value, Value::Object(id)
                if world.round_script.player_client(*id).is_some());
            Ok(Value::Int(player.into()))
        },
        "isalive" => |world, args| {
            let value = arg(args, 0)?.clone();
            let Ok(id) = entity_id(world, &value) else {
                return Ok(Value::Int(0));
            };
            let health = match players::entity_field(world, id, "health") {
                Value::Int(n) => n as f32,
                Value::Float(n) => n,
                _ => 0.0,
            };
            Ok(Value::Int((health > 0.0).into()))
        },
    );
    entity_methods!(registry, result;
        "getnormalhealth" => |world, receiver, _| @[id = entity_id] {
            let mut values = [0.0; 2];
            for (index, field) in ["health", "maxhealth"].into_iter().enumerate() {
                values[index] = match players::entity_field(world, id, field) {
                    Value::Int(value) => value as f32,
                    Value::Float(value) if value.is_finite() => value,
                    Value::Undefined => 0.0,
                    _ => return Err(format!("entity {field} must be a finite number")),
                };
            }
            let [health, maximum] = values;
            // Normalized health is a ratio, not a clamp: scripts can author health
            // above the usual maximum. Entities without a maximum report zero.
            Ok(Value::Float(if maximum == 0.0 {
                0.0
            } else {
                health / maximum
            }))
        },
        "piecestage" => |world, receiver, args| {
            let piece = int(args, 0)?;
            let stage = int(args, 1)?;
            let target = runtime(world)
                .presence_of(receiver)
                .ok_or("piecestage requires a model")?;
            Ok(Value::Int(i32::from(
                piece >= 0
                    && stage >= 0
                    && crate::model_behaviors::stage_matches(
                        &world,
                        crate::AuthorityModelOwner::ScriptModel(target),
                        piece as usize,
                        stage as usize,
                    ),
            )))
        },
        "damagepiece" set => |world, receiver, args| {
            let amount = int(args, 0)?;
            let piece = int(args, 1)?;
            let target = runtime(world)
                .presence_of(receiver)
                .ok_or("damagepiece requires a model")?;
            let attacker = args
                .get(2)
                .and_then(|v| runtime(world).player_client_of(v))
                .map(crate::ClientId);
            let origin = origin_of(world, receiver)?;
            runtime(world)
                .hits
                .push(super::super::entity_damage::ScriptHit {
                    piece: Some(piece),
                    target: super::super::entity_damage::HitTarget::Entity(target),
                    amount,
                    origin,
                    attacker,
                    attacker_entity: None,
                    inflictor: Some(target),
                    means: "MOD_EXPLOSIVE",
                    weapon: 0,
                    flags: 1,
                    hitloc: 0,
                });
        },
    );
    engine_fns!(registry, result;
        "spawn" => |world, args| {
            let classname = string(args, 0)?;
            let origin = vector(args, 1)?;
            let flags = optional(args, 2, int)?.unwrap_or(0);
            if !matches!(
                classname.as_str(),
                "script_origin"
                    | "script_model"
                    | "trigger_radius"
                    | "info_notnull"
                    | "info_notnull_big"
            ) {
                return Err(format!("unable to spawn \"{classname}\" entity"));
            }
            let cylinder = if classname == "trigger_radius" {
                Some((float(args, 3)?, float(args, 4)?))
            } else {
                None
            };
            let id = runtime(world).create_entity(EntityKind::Spawned, &classname)?;
            let presence = if matches!(classname.as_str(), "script_model" | "script_origin") {
                match presence::spawn_presence(world, origin) {
                    Ok(presence) => Some(presence),
                    Err(error) => {
                        runtime(world).delete_entity(id);
                        return Err(error);
                    }
                }
            } else {
                None
            };
            let number = presence.and_then(|id| world.gentity_number(id));
            let runtime = runtime(world);
            runtime.set_object_field(id, "origin", Value::Vector(origin));
            runtime.set_object_field(id, "angles", Value::Vector(ZERO));
            runtime.set_object_field(id, "spawnflags", Value::Int(flags));
            let entity = runtime.entities.get_mut(&id).unwrap();
            entity.cylinder = cylinder;
            entity.presence = presence;
            if let Some(number) = number {
                entity.number = number;
            }
            Ok(Value::Object(id))
        },
        "sortbydistance" => |world, args| {
            let values = array_values(world, arg(args, 0)?)?;
            let origin = vector(args, 1)?;
            let mut keyed = Vec::with_capacity(values.len());
            for value in values {
                keyed.push((distance_sq(origin_of(world, &value)?, origin), value));
            }
            keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
            new_array(world, keyed.into_iter().map(|(_, v)| v).collect())
        },
    );
    entity_methods!(registry, result;
        "delete" set => |world, receiver, args| {
            if !args.is_empty() {
                return Err("delete expects no arguments".into());
            }
            let id = entity_id(world, receiver)?;
            if runtime(world).player_client(id).is_some() {
                return Err("cannot delete a client entity".into());
            }
            if !runtime(world).can_receive_call(&id) {
                return Ok(Value::Undefined);
            }
            let item = match runtime(world).entities.get(&id).map(|e| &e.kind) {
                Some(super::super::entities::EntityKind::Item(number)) => Some(*number),
                _ => None,
            };
            if let Some(number) = item {
                world.despawn_dropped_item(number);
            }
            // Script code can still read fields after delete() in the same frame
            // (for example UAV bookkeeping). Retire at the scheduler's frame boundary.
            runtime(world).request_delete(id);
            crate::script::runtime::raise(world, Value::Object(id), "death", Vec::new());
        },
    );
}

fn register_placement(registry: &mut NativeRegistry) {
    entity_methods!(registry, result;
        "setorigin" set => |world, receiver, args| {
            let origin = vector(args, 0)?;
            let id = entity_id(world, receiver)?;
            if let Some(client) = runtime(world).player_client(id) {
                world.set_origin(crate::ClientId(client), origin);
                return Ok(Value::Undefined);
            }
            world.mechanics.stop(id, "origin");
            runtime(world).set_object_field(id, "origin", Value::Vector(origin));
        },
        "getorigin" => |world, receiver, _| @[id = entity_id] Ok(Value::Vector(vector_field(world, id, "origin"))),
        "gettagorigin" => |world, receiver, args| @[id = entity_id] {
            let tag = string(args, 0)?.to_ascii_lowercase();
            if runtime(world).player_client(id).is_some()
                && matches!(runtime(world).object_field(id, "model"), Value::String(_))
            {
                if let Some((position, _)) = presence::tag_world(world, id, &tag) {
                    return Ok(Value::Vector(position));
                }
                if tag != "tag_origin" {
                    return Err(format!("tag '{tag}' has no retained player bone"));
                }
            }
            let origin = vector_field(world, id, "origin");
            let offset = match presence::tag_lookup(world, id, &tag) {
                Some(Some(offset)) => offset,
                Some(None) if !tag.eq_ignore_ascii_case("tag_origin") => {
                    return Err(format!("tag '{tag}' does not exist on entity"));
                }
                _ => ZERO,
            };
            let axis = math_iw4::angles_to_axis(vector_field(world, id, "angles"));
            Ok(Value::Vector(std::array::from_fn(|i| {
                origin[i] + axis[0][i] * offset[0] + axis[1][i] * offset[1] + axis[2][i] * offset[2]
            })))
        },
    );
    engine_fns!(registry, result;
        "sethalfresparticles" set => |world, args| {
            if args.len() != 1 {
                return Err("SetHalfResParticles expects one integer".into());
            }
            world
                .round_script.engine
                .half_res_particles = int(args, 0)? != 0;
        },
    );
    entity_methods!(registry, result;
        "getshootatpos" => |world, receiver, _| @[id = entity_id] {
            let origin = vector_field(world, id, "origin");
            if let Some(client) = runtime(world).player_client(id) {
                if let Some(view) = world
                    .client_meta(crate::ClientId(client))
                    .and_then(|meta| meta.linked_weapon_view)
                {
                    return Ok(Value::Vector(view.origin));
                }
                let ps = world
                    .player(crate::ClientId(client))
                    .ok_or("player has no physical state")?;
                return Ok(Value::Vector([
                    ps.origin[0],
                    ps.origin[1],
                    ps.origin[2] + ps.view_height_current,
                ]));
            }
            if let Some((position, _)) = presence::tag_world(world, id, "tag_eye") {
                return Ok(Value::Vector(position));
            }
            if runtime(world).actors.contains_key(&id) {
                return Ok(Value::Vector(add(origin, [0.0, 0.0, 64.0])));
            }
            let (mins, maxs) = triggers::entity_bounds(world, id);
            Ok(Value::Vector(std::array::from_fn(|i| {
                origin[i] + (mins[i] + maxs[i]) * 0.5
            })))
        },
        "geteye" => |world, receiver, _| @[id = entity_id] {
            if let Some(client) = runtime(world).player_client(id)
                && let Some(view) = world
                    .client_meta(crate::ClientId(client))
                    .and_then(|meta| meta.linked_weapon_view)
            {
                return Ok(Value::Vector(view.origin));
            }
            let origin = vector_field(world, id, "origin");
            let height = match runtime(world).player_client(id) {
                Some(client) => world
                    .player(crate::ClientId(client))
                    .map_or(0.0, |ps| ps.view_height_current),
                None => 0.0,
            };
            Ok(Value::Vector(add(origin, [0.0, 0.0, height])))
        },
        "getpointinbounds" => |world, receiver, args| @[id = entity_id] {
            let origin = vector_field(world, id, "origin");
            let scale = [float(args, 0)?, float(args, 1)?, float(args, 2)?];
            let (mins, maxs) = triggers::entity_bounds(world, id);
            Ok(Value::Vector(std::array::from_fn(|i| {
                origin[i] + (maxs[i] + mins[i]) * 0.5 + (maxs[i] - mins[i]) * 0.5 * scale[i]
            })))
        },
        "getcentroid" => |world, receiver, _| @[id = entity_id] {
            let origin = vector_field(world, id, "origin");
            let (mins, maxs) = triggers::entity_bounds(world, id);
            Ok(Value::Vector(std::array::from_fn(|i| {
                origin[i] + (maxs[i] + mins[i]) * 0.5
            })))
        },
        "stoplookat" set => |world, receiver, _| @[id = entity_id] {
            let runtime = &mut world.round_script;
            runtime.set_object_field(id, "lookattext", Value::Undefined);
            runtime.set_object_field(id, "lookatsubtext", Value::Undefined);
        },
        "gettagangles" => |world, receiver, args| @[id = entity_id] {
            let tag = string(args, 0)?.to_ascii_lowercase();
            match presence::tag_world(world, id, &tag) {
                Some((_, axis)) => Ok(Value::Vector(math_iw4::axis_to_angles(axis))),
                None if tag.eq_ignore_ascii_case("tag_origin") => {
                    Ok(Value::Vector(vector_field(world, id, "angles")))
                }
                None => Err(format!("tag '{tag}' does not exist on entity")),
            }
        },
        "getvelocity" => |world, receiver, _| @[id = entity_id] {
            if let Some(client) = runtime(world).player_client(id) {
                return Ok(Value::Vector(
                    world
                        .player(crate::ClientId(client))
                        .map_or(ZERO, |ps| ps.velocity),
                ));
            }
            if let Some(actor) = world.round_script.actors.get(&id) {
                return Ok(Value::Vector(actor.motion.velocity));
            }
            let now = now_ms(world);
            Ok(Value::Vector(world.mechanics.velocity(id, now)))
        },
        "getentitynumber" => |world, receiver, _| @[id = entity_id] Ok(Value::Int(world.round_script.entities[&id].number)),
    );
}

fn set_aim_assist(world: &mut World, receiver: &Value, enabled: bool) -> Result<Value, String> {
    let id = entity_id(world, receiver)?;
    let runtime = runtime(world);
    if runtime.profile != asset_core::RuntimeProfile::Campaign {
        return Err("aim assist: requires campaign entity contract".into());
    }
    let entity = runtime.entities.get_mut(&id).unwrap();
    if !matches!(
        entity.classname.as_ref(),
        "script_model" | "script_brushmodel"
    ) {
        return Err("aim assist: entity is not a script mover".into());
    }
    entity.aim_assist = enabled;
    Ok(Value::Undefined)
}

fn register_appearance(registry: &mut NativeRegistry) {
    entity_methods!(registry, result;
        "enableaimassist" => |world, receiver, _| set_aim_assist(world, receiver, true),
        "disableaimassist" => |world, receiver, _| set_aim_assist(world, receiver, false),
    );
    macro_rules! appearance_flags {
        ($($name:literal => $field:ident = $on:literal),* $(,)?) => {$(
            registry.register(Namespace::Method, $name, |world, receiver, _| {
                with_entity(world, receiver, |entity| entity.$field = $on)
            });
        )*};
    }
    appearance_flags!(
        "startusingheroonlylighting" => hero_only_lighting = true,
        "stopusingheroonlylighting" => hero_only_lighting = false,
        "startusinglessfrequentlighting" => less_frequent_lighting = true,
        "stopusinglessfrequentlighting" => less_frequent_lighting = false,
    );

    entity_methods!(registry, result;
        "setmodel" set => |world, receiver, args| {
            let model = string(args, 0)?;
            let id = entity_id(world, receiver)?;
            runtime(world).set_object_field(id, "model", Value::string(&model));
            players::dress_insertion_glow(world, id, &model);
            player_appearance::sync_receiver(world, id);
        },
        "clonebrushmodeltoscriptmodel" set => |world, receiver, args| {
            let id = entity_id(world, receiver)?;
            let source = entity_id(world, arg(args, 0)?)?;
            let runtime = runtime(world);
            let Some(brush) = runtime.entities[&source].brush else {
                return Ok(Value::Undefined);
            };
            let origin = match runtime.object_field(id, "origin") {
                Value::Vector(v) => v,
                _ => ZERO,
            };
            let angles = match runtime.object_field(id, "angles") {
                Value::Vector(v) => v,
                _ => ZERO,
            };
            let entity = runtime.entities.get_mut(&id).unwrap();
            entity.brush = Some(brush);
            let presence = entity.presence;

            if let Some(presence) = presence
                && let Some(row) =
                    world.collision_owner_mut(presence)
            {
                row.linked_brushes = vec![crate::bullet_collision::LinkedBrushCollisionBrush {
                    cmodel_handle: brush,
                    origin,
                    angles,
                }];
            }
        },
    );
    fn visibility(world: &mut World, receiver: &Value, hidden: bool) -> Result<Value, String> {
        with_entity(world, receiver, |e| {
            e.hidden = hidden;
            e.shown_to = 0;
            e.hidden_from = 0;
        })
    }
    fn visibility_and_solidity(
        world: &mut World,
        receiver: &Value,
        hidden: bool,
    ) -> Result<Value, String> {
        with_entity(world, receiver, |e| {
            e.hidden = hidden;
            e.shown_to = 0;
            e.solid = !hidden;
        })
    }
    entity_methods!(registry, result;
        "hide" => |world, receiver, _| visibility(world, receiver, true),
        "show" => |world, receiver, _| visibility(world, receiver, false),
        "showtoplayer" => |world, receiver, args| {
            let player = args.first().ok_or("showToPlayer: missing player")?;
            let client = runtime(world)
                .player_client_of(player)
                .filter(|client| *client < 64)
                .ok_or("showToPlayer: parameter 1 is not a player")?;
            with_entity(world, receiver, |e| e.shown_to |= 1 << client)
        },
        "solid" => |world, receiver, _| with_entity(world, receiver, |e| e.solid = true),
        "notsolid" => |world, receiver, _| with_entity(world, receiver, |e| e.solid = false),
        "invisiblenotsolid" => |world, receiver, _| visibility_and_solidity(world, receiver, true),
        "visiblesolid" => |world, receiver, _| visibility_and_solidity(world, receiver, false),
        "setcontents" => |world, receiver, args| {
            let contents = int(args, 0)?;
            let mut previous = 0;
            with_entity(world, receiver, |e| {
                previous = match e.contents {
                    0 if e.solid => crate::bullet_collision::CONTENTS_SOLID as i32,
                    c => c,
                };
                e.contents = contents;
                e.solid = contents != 0;
            })?;
            Ok(Value::Int(previous))
        },
        "setlightintensity" => |world, receiver, args| {
            let value = float(args, 0)?;
            with_entity(world, receiver, |e| e.light = value)
        },
        "getlightintensity" => |world, receiver, _| @[id = entity_id] Ok(Value::Float(world.round_script.entities[&id].light)),
    );
}

fn slide_object(world: &mut World, receiver: &Value) -> Result<u64, String> {
    let object = entity_id(world, receiver)?;
    let entity = &world.round_script.entities[&object];
    if !matches!(
        &*entity.classname,
        "script_model" | "script_brushmodel" | "script_origin" | "light"
    ) {
        return Err(
            "slide movement requires a script_model, script_brushmodel, script_origin or light"
                .into(),
        );
    }
    Ok(object)
}

fn register_motion(registry: &mut NativeRegistry) {
    super::super::entity_links::register(registry);

    entity_methods!(registry, result;
        "linkto" set => |world, receiver, args| {
            if let Some(client) = runtime(world).player_client_of(receiver) {
                super::player::link_to(
                    world,
                    receiver,
                    &args[..args.len().min(2)],
                    players::LinkView::Free,
                )?;
                if let Some(origin) = optional(args, 2, vector)? {
                    let angles = optional(args, 3, vector)?.unwrap_or(ZERO);
                    if let Some(link) = runtime(world)
                        .players
                        .get_mut(&client)
                        .and_then(|slot| slot.link.as_mut())
                    {
                        link.origin = origin;
                        link.angles = angles;
                    }
                }
                return Ok(Value::Undefined);
            }
            let parent = entity_id(world, arg(args, 0)?)?;
            let id = entity_id(world, receiver)?;
            super::super::entity_links::require_enabled(world, id)?;
            players::links::validate_parent(world, id, parent)?;
            let tag = optional(args, 1, string)?
                .map(|tag| tag.to_ascii_lowercase())
                .filter(|tag| !tag.is_empty())
                .map(Arc::<str>::from);
            let (parent_origin, parent_axis) =
                players::link_parent_pose(world, parent, tag.as_deref())?;
            let (origin, angles) = match optional(args, 2, vector)? {
                Some(offset) => (offset, optional(args, 3, vector)?.unwrap_or(ZERO)),
                None => {
                    let delta = sub(vector_field(world, id, "origin"), parent_origin);
                    let child_axis = math_iw4::angles_to_axis(vector_field(world, id, "angles"));
                    (
                        std::array::from_fn(|i| dot(delta, parent_axis[i])),
                        math_iw4::axis_to_angles(math_iw4::matrix_multiply(
                            child_axis,
                            transpose(parent_axis),
                        )),
                    )
                }
            };
            if !origin.into_iter().chain(angles).all(f32::is_finite) {
                return Err("link offsets must be finite".into());
            }
            runtime(world).entities.get_mut(&id).unwrap().linked_to =
                Some(super::super::entities::Link {
                    parent,
                    origin,
                    angles,
                    tag,
                    scripted_parent: None,
                    blend: None,
                });
        },
        "unlink" => |world, receiver, _| {
            if let Some(client) = runtime(world).player_client_of(receiver) {
                players::unlink_player(world, client);
            }
            with_entity(world, receiver, |e| e.linked_to = None)
        },
        "moveslide" set => |world, receiver, args| {
            if args.len() != 3 {
                return Err("MoveSlide expects center offset, radius and velocity".into());
            }
            let object = slide_object(world, receiver)?;
            let center = vector(args, 0)?;
            let radius = float(args, 1)?;
            let velocity = vector(args, 2)?;
            let origin = vector_field(world, object, "origin");
            if !radius.is_finite()
                || radius < 0.0
                || center
                    .iter()
                    .chain(velocity.iter())
                    .chain(origin.iter())
                    .any(|v| !v.is_finite())
            {
                return Err(
                    "slide pose, bounds and velocity must be finite with a nonnegative radius".into(),
                );
            }
            if center
                .iter()
                .any(|v| !(v - radius).is_finite() || !(v + radius).is_finite())
            {
                return Err("slide bounds must be finite".into());
            }
            world.mechanics.slide(
                object,
                super::super::mechanics::Slide {
                    center,
                    radius,
                    velocity,
                },
            );
        },
        "stopmoveslide" set => |world, receiver, args| {
            if !args.is_empty() {
                return Err("StopMoveSlide expects no arguments".into());
            }
            let object = slide_object(world, receiver)?;
            world.mechanics.stop_slide(object);
        },
        "movex" => |world, receiver, args| move_axis(world, receiver, args, 0),
        "movey" => |world, receiver, args| move_axis(world, receiver, args, 1),
        "movez" => |world, receiver, args| move_axis(world, receiver, args, 2),
        "islinked" => |world, receiver, _| @[id = entity_id] {
            let runtime = &world.round_script;
            let parent = if let Some(client) = runtime.player_client_of(receiver) {
                runtime
                    .players
                    .get(&client)
                    .and_then(|slot| slot.link.as_ref())
                    .map(|link| link.parent)
            } else {
                runtime.entities[&id]
                    .linked_to
                    .as_ref()
                    .map(|link| link.parent)
            };
            Ok(Value::Int(i32::from(
                parent.is_some_and(|parent| runtime.live(&parent)),
            )))
        },
        "localtoworldcoords" => |world, receiver, args| {
            if args.len() != 1 {
                return Err("LocalToWorldCoords expects a local vector".into());
            }
            let local = vector(args, 0)?;
            let id = entity_id(world, receiver)?;
            let origin = vector_field(world, id, "origin");
            let angles = vector_field(world, id, "angles");
            if local
                .iter()
                .chain(origin.iter())
                .chain(angles.iter())
                .any(|v| !v.is_finite())
            {
                return Err("transform pose and vector must be finite".into());
            }
            let axis = math_iw4::angles_to_axis(angles);
            let point = std::array::from_fn(|i| {
                origin[i] + local[0] * axis[0][i] + local[1] * axis[1][i] + local[2] * axis[2][i]
            });
            if point.iter().any(|v: &f32| !v.is_finite()) {
                return Err("transformed point must be finite".into());
            }
            Ok(Value::Vector(point))
        },
        "moveto" => |world, receiver, args| {
            let to = vector(args, 0)?;
            let time = float(args, 1)?;
            let duration = seconds_ms(time)?;
            let id = entity_id(world, receiver)?;
            let from = vector_field(world, id, "origin");
            start_ramp(world, receiver, args, "origin", time, duration, (from, to))
        },
        "movegravity" => |world, receiver, args| {
            let velocity = vector(args, 0)?;
            let duration = seconds_ms(float(args, 1)?)?;
            let id = entity_id(world, receiver)?;
            let from = vector_field(world, id, "origin");
            start_motion(
                world,
                receiver,
                "origin",
                MotionPath::Ballistic { from, velocity },
                duration,
                "movedone",
            )
        },
        "rotateto" => |world, receiver, args| {
            let to = vector(args, 0)?;
            let time = float(args, 1)?;
            let duration = seconds_ms(time)?;
            let id = entity_id(world, receiver)?;
            let from = vector_field(world, id, "angles");
            let to = std::array::from_fn(|i| {
                let delta = (to[i] - from[i]) % 360.0;
                let delta = if delta > 180.0 {
                    delta - 360.0
                } else if delta < -180.0 {
                    delta + 360.0
                } else {
                    delta
                };
                from[i] + delta
            });
            start_ramp(world, receiver, args, "angles", time, duration, (from, to))
        },
        "rotatepitch" => |world, receiver, args| rotate_by(world, receiver, args, 0),
        "rotateyaw" => |world, receiver, args| rotate_by(world, receiver, args, 1),
        "rotateroll" => |world, receiver, args| rotate_by(world, receiver, args, 2),
        "rotatevelocity" => |world, receiver, args| {
            let velocity = vector(args, 0)?;
            let time = float(args, 1)?;
            let duration = seconds_ms(time)?;
            let id = entity_id(world, receiver)?;
            let from = vector_field(world, id, "angles");
            let to = add(from, scale(velocity, time));
            start_ramp(world, receiver, args, "angles", time, duration, (from, to))
        },
        "addpitch" => |world, receiver, args| add_angle(world, receiver, args, 0),
        "addyaw" => |world, receiver, args| add_angle(world, receiver, args, 1),
        "addroll" => |world, receiver, args| add_angle(world, receiver, args, 2),
        "istouching" => |world, receiver, args| @[id = entity_id] {
            let other = arg(args, 0)?.clone();
            let Ok(other) = entity_id(world, &other) else {
                return Ok(Value::Int(0));
            };
            Ok(Value::Int(triggers::is_touching(world, id, other).into()))
        },
        "placespawnpoint" set => |world, receiver, _| @[id = entity_id] {
            let start = vector_field(world, id, "origin");
            let up = add(start, [0.0, 0.0, 128.0]);
            let t = trace(
                world,
                start,
                up,
                PLAYER_MINS,
                PLAYER_MAXS,
                MASK_PLAYER_SOLID,
            );
            let top = lerp(start, up, t.fraction);
            let down = add(top, [0.0, 0.0, -262_144.0]);
            let t = trace(
                world,
                top,
                down,
                PLAYER_MINS,
                PLAYER_MAXS,
                MASK_PLAYER_SOLID,
            );
            let ground = lerp(top, down, t.fraction);
            runtime(world).set_object_field(id, "origin", Value::Vector(ground));
        },
    );
}

fn register_attachments(registry: &mut NativeRegistry) {
    use Namespace::Method;

    entity_methods!(registry, result;
        "attach" set => |world, receiver, args| {
            let model: Arc<str> = string(args, 0)?.into();
            let tag: Arc<str> = optional(args, 1, string)?.unwrap_or(String::new()).into();
            let id = entity_id(world, receiver)?;
            {
                let runtime = runtime(world);
                let entity = runtime.entities.get_mut(&id).unwrap();
                if entity
                    .attachments
                    .iter()
                    .any(|(m, t)| *m == model && *t == tag)
                {
                    return Err(format!("model '{model}' already attached to tag '{tag}'"));
                }
                entity.attachments.push((model, tag));
            }
            player_appearance::sync_receiver(world, id);
        },
        "detach" set => |world, receiver, args| {
            let model: Arc<str> = string(args, 0)?.into();
            let tag = if args.len() > 1 {
                string(args, 1)?
            } else {
                String::new()
            };
            let id = entity_id(world, receiver)?;
            {
                let runtime = runtime(world);
                let entity = runtime.entities.get_mut(&id).unwrap();
                let index = entity
                    .attachments
                    .iter()
                    .position(|(m, t)| m.eq_ignore_ascii_case(&model) && t.eq_ignore_ascii_case(&tag))
                    .ok_or_else(|| format!("model '{model}' is not attached"))?;
                entity.attachments.remove(index);
            }
            player_appearance::sync_receiver(world, id);
        },
        "detachall" => |world, receiver, _| {
            let result = with_entity(world, receiver, |e| e.attachments.clear())?;
            let object = entity_id(world, receiver)?;
            player_appearance::sync_receiver(world, object);
            Ok(result)
        },
        "getattachsize" => |world, receiver, _| @[id = entity_id] {
            Ok(Value::Int(
                world.round_script.entities[&id].attachments.len() as i32,
            ))
        },
    );
    macro_rules! attachment_getters {
        ($($name:literal => $field:tt),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                let index = int(args, 0)?;
                let id = entity_id(world, receiver)?;
                let entity = &world.round_script.entities[&id];
                let attachment = entity.attachments.get(index.max(0) as usize).ok_or("bad attachment index")?;
                Ok(Value::String(attachment.$field.clone().into()))
            });
        )*};
    }
    attachment_getters!("getattachmodelname" => 0, "getattachtagname" => 1);
}

fn register_sound_and_fx(registry: &mut NativeRegistry) {
    engine_fns!(registry, result;
        "playfx" set => |world, args| {
            let name = name(world, int(args, 0)?)?;
            if runtime(world)
                .restart
                .as_ref()
                .is_some_and(|plan| plan.absent_effects.contains(&name))
            {
                return Ok(Value::Undefined);
            }
            let origin = vector(args, 1)?;
            let forward = optional(args, 2, vector)?.unwrap_or([0.0, 0.0, 1.0]);
            let index = world.effect_name_index(&name);
            world_event(
                world,
                entity_iw4::EntityEventKind::PLAY_FX,
                index,
                origin,
                forward,
            );
        },
        "playfxontag" => |world, args| fx_on_tag(world, args, entity_iw4::EntityEventKind::PLAY_FX_ON_TAG),
        "stopfxontag" => |world, args| fx_on_tag(world, args, entity_iw4::EntityEventKind::STOP_FX_ON_TAG),
        "playsoundatpos" set => |world, args| {
            let origin = vector(args, 0)?;
            let alias = string(args, 1)?;
            play_sound_at(world, origin, &alias)?;
        },
    );
    entity_methods!(registry, result;
        "playloopsound" => |world, receiver, args| {
            let alias: Arc<str> = string(args, 0)?.into();
            with_entity(world, receiver, |e| e.loop_sound = Some(alias))
        },
        "stoploopsound" => |world, receiver, _| with_entity(world, receiver, |e| e.loop_sound = None),
        "playsound" => |world, receiver, args| super::super::audio::waits::play(world, receiver, args, false),
        "playsoundasmaster" => |world, receiver, args| super::super::audio::waits::play(world, receiver, args, true),
        "playsoundtoplayer" set => |world, receiver, args| {
            let alias = string(args, 0)?;
            let client = super::player::player(world, arg(args, 1)?)?;
            let origin = origin_of(world, receiver)?;
            let number = i32::from(clipmap_iw4::trace::ENTITYNUM_WORLD);
            sound_to(
                world,
                crate::EventAudience::Client(crate::ClientId(client)),
                &alias,
                number,
                origin,
            );
        },
        "playsoundtoteam" set => |world, receiver, args| {
            let alias = string(args, 0)?;
            let team = string(args, 1)?;
            let except = match args.get(2) {
                Some(value) if !matches!(value, Value::Undefined) => {
                    Some(super::player::player(world, value)?)
                }
                _ => None,
            };
            let origin = origin_of(world, receiver)?;
            let number = i32::from(clipmap_iw4::trace::ENTITYNUM_WORLD);
            let clients = team_clients(world, &team, except);
            if !clients.is_empty() {
                sound_to(
                    world,
                    crate::EventAudience::Clients(clients),
                    &alias,
                    number,
                    origin,
                );
            }
        },
    );
}

fn register_entity_state(registry: &mut NativeRegistry) {
    use Namespace::Method;

    macro_rules! entity_accepts {
        ($($name:literal),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, _| {
                entity_id(world, receiver)?;
                Ok(Value::Undefined)
            });
        )*};
    }
    macro_rules! entity_flags {
        ($($name:literal => $field:ident),* $(,)?) => {$(
            registry.register(Method, $name, |world, receiver, args| {
                let on = int(args, 0)? != 0;
                with_entity(world, receiver, |e| e.$field = on)
            });
        )*};
    }
    entity_flags!("setcandamage" => can_damage, "setcanradiusdamage" => can_radius_damage);
    super::super::model_parts::register(registry);
    entity_methods!(registry, result;
        "scriptmodelplayanim" => |world, receiver, args| {
            let clip = match arg(args, 0)? {
                Value::Animation { name, .. } => name.clone(),
                Value::String(name) => name.clone().into(),
                other => return Err(format!("{} is not an animation", kind(other))),
            };
            with_entity(world, receiver, |e| e.anim_op = Some(Some(clip)))
        },
        "scriptmodelclearanim" => |world, receiver, _| with_entity(world, receiver, |e| e.anim_op = Some(None)),
    );
    entity_accepts![
        "willneverchange",
        "laseron",
        "laseroff",
        "laserforceon",
        "laserforceoff",
        "logstring",
    ];
}

fn register_traces(registry: &mut NativeRegistry) {
    use Namespace::Function;

    engine_fns!(registry, result;
        "getgroundposition" => |world, args| {
            let origin = vector(args, 0)?;
            let radius = float(args, 1)?;
            let depth = if args.len() > 2 {
                float(args, 2)?
            } else {
                DEFAULT_GROUND_SEARCH_DEPTH
            };
            let lift = if args.len() > 3 {
                float(args, 3)?
            } else {
                radius.max(MIN_GROUND_SEARCH_LIFT)
            };
            if !origin
                .into_iter()
                .chain([radius, depth, lift])
                .all(f32::is_finite)
                || radius < 0.0
            {
                return Err(
                    "ground position requires finite parameters and a nonnegative radius".into(),
                );
            }
            let start = [origin[0], origin[1], origin[2] + lift];
            let end = [origin[0], origin[1], origin[2] - depth];
            let mins = [-radius, -radius, 0.0];
            let maxs = [radius, radius, 2.0 * radius];
            if !start.into_iter().chain(end).chain(maxs).all(f32::is_finite)
                || !(end[2] - start[2]).is_finite()
            {
                return Err("ground position search bounds must be finite".into());
            }
            let hit = trace(world, start, end, mins, maxs, MASK_GROUND_POSITION);
            if hit.startsolid != 0 {
                return Err("ground position check starts in solid".into());
            }
            Ok(Value::Vector(lerp(start, end, hit.fraction)))
        },
        "bullettrace" => |world, args| {
            let (start, end) = (vector(args, 0)?, vector(args, 1)?);
            let mask = shot_mask(args)?;
            let ignore = trace_ignore(world, args.get(3));
            let outcome = entity_trace(world, start, end, mask, ignore);
            let (fraction, position, normal, collider) = match outcome {
                TraceOutcome::Hit {
                    fraction,
                    end,
                    normal,
                    collider,
                } => (fraction, end, normal, Some(collider)),
                TraceOutcome::StartSolid { collider, end } => (0.0, end, ZERO, collider),
                TraceOutcome::Miss { end } => (1.0, end, ZERO, None),
                TraceOutcome::Invalid { reason } => {
                    return Err(match reason {
                        crate::TraceInvalidReason::NonFiniteInput => "trace coordinates must be finite",
                        crate::TraceInvalidReason::PortalLimit => "trace exceeds portal crossing limit",
                        crate::TraceInvalidReason::WorldUnavailable => {
                            "trace starts in an unavailable world"
                        }
                    }
                    .into());
                }
            };
            let (normal, surface) = match collider {
                Some(collider) if fraction < 1.0 => (normal, surface_name(collider)),
                _ => {
                    let d = sub(end, start);
                    let len = dot(d, d).sqrt();
                    (if len > 0.0 { scale(d, 1.0 / len) } else { ZERO }, "none")
                }
            };
            let entity = collider.map_or(Value::Undefined, |c| collider_entity(world, c));
            keyed_array(
                world,
                vec![
                    ("fraction", Value::Float(fraction)),
                    ("position", Value::Vector(position)),
                    ("entity", entity),
                    ("normal", Value::Vector(normal)),
                    ("surfacetype", Value::string(surface)),
                ],
            )
        },
        "bullettracepassed" => |world, args| {
            let (start, end) = (vector(args, 0)?, vector(args, 1)?);
            let mask = shot_mask(args)?;
            let ignore = trace_ignore(world, args.get(3));
            let passed = matches!(
                entity_trace(world, start, end, mask, ignore),
                TraceOutcome::Miss { .. }
            );
            Ok(Value::Int(passed.into()))
        },
        "sighttracepassed" => |world, args| {
            let (start, end) = (vector(args, 0)?, vector(args, 1)?);
            let mask = if int(args, 2)? != 0 {
                MASK_SIGHT_FULL
            } else {
                MASK_SIGHT_REDUCED
            };
            let ignored = args.get(3).and_then(|value| match value {
                Value::Object(id) if world.round_script.entities.contains_key(id) => Some(*id),
                _ => None,
            });
            let hit = super::super::trace::sight(world, start, end, mask, ignored.as_slice());
            Ok(Value::Int(i32::from(
                hit.fraction == 1. && hit.startsolid == 0 && hit.allsolid == 0,
            )))
        },
    );
    macro_rules! physics_traces {
        ($($name:literal => $mins:expr, $maxs:expr);* $(;)?) => {$(
            registry.register(Function, $name, |world, _, args| {
                let (start, end) = (vector(args, 0)?, vector(args, 1)?);
                let t = trace(world, start, end, $mins, $maxs, MASK_PLAYER_SOLID);
                Ok(Value::Vector(lerp(start, end, t.fraction)))
            });
        )*};
    }
    physics_traces!(
        "physicstrace" => ZERO, ZERO;
        "playerphysicstrace" => PLAYER_MINS, PLAYER_MAXS;
    );
    engine_fns!(registry, result;
        "spawnsighttrace" => |world, args| {
            let (start, end) = (vector(args, 1)?, vector(args, 2)?);
            Ok(Value::Int(
                trace_passed(world, start, end, MASK_SHOT).into(),
            ))
        },
        "canspawn" => |world, args| {
            let origin = vector(args, 0)?;
            let t = trace(
                world,
                origin,
                origin,
                PLAYER_MINS,
                PLAYER_MAXS,
                MASK_PLAYER_SOLID,
            );
            Ok(Value::Int((t.startsolid == 0 && t.allsolid == 0).into()))
        },
        "positionwouldtelefrag" => |world, args| {
            let origin = vector(args, 0)?;
            let blocked = world.client_ids_sorted().into_iter().any(|id| {
                world.player(id).is_some_and(|ps| {
                    ps.pm_type < playerstate_iw4::PM_TYPE_SPECTATOR
                        && world
                            .client_meta(id)
                            .is_some_and(|m| m.lifecycle == crate::ClientLifecycle::Alive)
                        && (0..3).all(|i| {
                            origin[i] + PLAYER_MINS[i] <= ps.origin[i] + PLAYER_MAXS[i]
                                && origin[i] + PLAYER_MAXS[i] >= ps.origin[i] + PLAYER_MINS[i]
                        })
                })
            });
            Ok(Value::Int(blocked.into()))
        },
    );
    entity_methods!(registry, result;
        "sightconetrace" => |world, receiver, args| cone_trace(world, receiver, args, SIGHT_CONE_MASK),
        "damageconetrace" => |world, receiver, args| cone_trace(world, receiver, args, DAMAGE_CONE_MASK),
    );
}

fn register_match(registry: &mut NativeRegistry) {
    use Namespace::Function;

    macro_rules! team_state {
        ($($set:literal, $get:literal => $field:ident),* $(,)?) => {$(
            registry.register(Function, $set, |world, _, args| {
                let team = team_key(args)?;
                let value = int(args, 1)?;
                runtime(world).engine.$field.insert(team, value);
                Ok(Value::Undefined)
            });
            registry.register(Function, $get, |world, _, args| {
                let team = team_key(args)?;
                Ok(Value::Int(runtime(world).engine.$field.get(&team).copied().unwrap_or(0)))
            });
        )*};
    }
    team_state!(
        "setteamscore", "getteamscore" => team_scores,
        "setteamradar", "getteamradar" => team_radar,
    );
    engine_fns!(registry, result;
        "blockteamradar" set => |world, args| {
            let team = team_key(args)?;
            runtime(world).engine.team_radar_blocked.insert(team);
        },
        "unblockteamradar" set => |world, args| {
            let team = team_key(args)?;
            runtime(world).engine.team_radar_blocked.remove(&team);
        },
        "setgameendtime" set => |world, args| {
            let time = int(args, 0)?;
            runtime(world).engine.game_end_time = time;
        },
        "setmapcenter" set => |world, args| {
            let center = vector(args, 0)?;
            runtime(world).engine.map_center = center;
        },
        "setwinningteam" set => |world, args| {
            let team = team_key(args)?;
            runtime(world).engine.winning_team = Some(team);
        },
    );
    engine_fns!(registry, result;
        "getnorthyaw" => |world, _| {
            let yaw = runtime(world)
                .engine
                .worldspawn
                .get("northyaw")
                .map_or(0.0, |v| super::iw4::atof(v) as f32);
            Ok(Value::Float(yaw))
        },
        "setnorthyaw" set => |world, args| {
            let yaw = float(args, 0)?;
            runtime(world)
                .engine
                .worldspawn
                .insert("northyaw".into(), yaw.to_string());
        },
        "getculldist" => |world, _| {
            let dist = world
                .match_script
                .dvars
                .get("r_culldist")
                .and_then(|v| v.parse::<f32>().ok())
                .unwrap_or(0.0);
            Ok(Value::Float(dist))
        },
        "setculldist" set => |world, args| {
            let dist = float(args, 0)?;
            super::iw4::set_dvar(world, "r_culldist", &dist.to_string());
        },
        "deleteglass" => |_, _| Ok(Value::Undefined),
        "transformmove" => |world, args| {
            if args.len() < 6 {
                return Err("TransformMove requires 6 arguments".into());
            }
            let pos_t1 = vector(args, 0)?;
            let ang_t1 = vector(args, 1)?;
            let pos_t2 = vector(args, 2)?;
            let ang_t2 = vector(args, 3)?;
            let pos_e = vector(args, 4)?;
            let ang_e = vector(args, 5)?;

            let axis_t1 = math_iw4::angles_to_axis(ang_t1);
            let axis_t2 = math_iw4::angles_to_axis(ang_t2);
            let axis_e = math_iw4::angles_to_axis(ang_e);

            let delta = [
                pos_e[0] - pos_t1[0],
                pos_e[1] - pos_t1[1],
                pos_e[2] - pos_t1[2],
            ];
            let local_pos = [
                delta[0] * axis_t1[0][0] + delta[1] * axis_t1[0][1] + delta[2] * axis_t1[0][2],
                delta[0] * axis_t1[1][0] + delta[1] * axis_t1[1][1] + delta[2] * axis_t1[1][2],
                delta[0] * axis_t1[2][0] + delta[1] * axis_t1[2][1] + delta[2] * axis_t1[2][2],
            ];
            let mut axis_rel = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in 0..3 {
                    axis_rel[i][j] = axis_t1[0][i] * axis_e[0][j]
                        + axis_t1[1][i] * axis_e[1][j]
                        + axis_t1[2][i] * axis_e[2][j];
                }
            }

            let new_pos = [
                pos_t2[0]
                    + local_pos[0] * axis_t2[0][0]
                    + local_pos[1] * axis_t2[1][0]
                    + local_pos[2] * axis_t2[2][0],
                pos_t2[1]
                    + local_pos[0] * axis_t2[0][1]
                    + local_pos[1] * axis_t2[1][1]
                    + local_pos[2] * axis_t2[2][1],
                pos_t2[2]
                    + local_pos[0] * axis_t2[0][2]
                    + local_pos[1] * axis_t2[1][2]
                    + local_pos[2] * axis_t2[2][2],
            ];
            let new_axis = math_iw4::matrix_multiply(axis_t2, axis_rel);
            let new_angles = math_iw4::axis_to_angles(new_axis);

            let rt = runtime(world);
            let id = rt.vm.next_object;
            rt.vm.next_object = id.checked_add(1).ok_or("object identifier exhausted")?;
            rt.vm.objects.insert(id, std::collections::BTreeMap::new());
            rt.set_object_field(id, "origin", Value::Vector(new_pos));
            rt.set_object_field(id, "angles", Value::Vector(new_angles));
            Ok(Value::Object(id))
        },
        "gettimesincelastpaused" => |world, _| {
            let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
            Ok(Value::Int(now))
        },
        "setsunlight" set => |world, args| {
            let r = float(args, 0)?;
            let g = float(args, 1)?;
            let b = float(args, 2)?;
            runtime(world)
                .engine
                .worldspawn
                .insert("sunlight".into(), format!("{r} {g} {b}"));
            super::iw4::set_dvar(world, "r_lightTweakSunLight", &format!("{r} {g} {b}"));
        },
        "getmapsunlight" => |world, _| {
            let sun = runtime(world)
                .engine
                .worldspawn
                .get("sunlight")
                .cloned()
                .unwrap_or_else(|| "1 1 1".into());
            let parts: Vec<f32> = sun
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if parts.len() == 3 {
                Ok(Value::Vector([parts[0], parts[1], parts[2]]))
            } else {
                Ok(Value::Vector([1.0, 1.0, 1.0]))
            }
        },
    );
    engine_fns!(registry, result;
        "resetsunlight" set => |world, _| {
            runtime(world).engine.worldspawn.remove("sunlight");
            super::iw4::set_dvar(world, "r_lightTweakSunLight", "1 1 1");
        },
        "resetsundirection" set => |world, _| super::iw4::set_dvar(world, "r_lightTweakSunDirection", "0 0 0"),
        "enableforcedsunshadows" set => |world, _| super::iw4::set_dvar(world, "sm_sunEnable", "1"),
        "disableforcedsunshadows" set => |world, _| super::iw4::set_dvar(world, "sm_sunEnable", "0"),
        "enableforcednosunshadows" set => |world, _| super::iw4::set_dvar(world, "sm_sunEnable", "0"),
        "enableouterspacemodellighting" set => |world, _| super::iw4::set_dvar(world, "r_outerSpaceModelLighting", "1"),
        "disableouterspacemodellighting" set => |world, _| super::iw4::set_dvar(world, "r_outerSpaceModelLighting", "0"),
        "sethalfresparticles" set => |world, args| {
            let enable = if !args.is_empty() {
                int(args, 0)? != 0
            } else {
                true
            };
            super::iw4::set_dvar(world, "r_halfResParticles", if enable { "1" } else { "0" });
        },
    );
    for name in ["physicsjolt", "physicsjitter", "bullettracer"] {
        registry.register(Function, name, |_, _, _| Ok(Value::Undefined));
    }
    entity_methods!(registry, result;
        "joltbody" => |_, _, _| Ok(Value::Undefined),
    );
    engine_fns!(registry, result;
        "getpartname" => |_world, args| {
            let index = if args.len() > 1 { int(args, 1)? } else { 0 };
            Ok(Value::string(if index == 0 { "tag_origin" } else { "" }))
        },
    );
    entity_methods!(registry, result;
        "dontinterpolate" set => |world, receiver, _| @[id = entity_id] runtime(world).set_object_field(id, "dont_interpolate", Value::Int(1)),
    );
    fn hidden_client_number(world: &World, value: Option<&Value>) -> i32 {
        value
            .and_then(|value| entity_id(world, value).ok())
            .and_then(|id| world.round_script.entities.get(&id))
            .map_or(0, |e| e.number)
    }
    entity_methods!(registry, result;
        "hideonclient" set => |world, receiver, args| @[id = entity_id] {
            let client_num = hidden_client_number(world, args.first());
            runtime(world).set_object_field(id, "hide_on_client", Value::Int(client_num));
        },
    );
    engine_fns!(registry, result;
        "hideonclient" set => |world, args| {
            if let Some(value) = args.first()
                && let Ok(id) = entity_id(world, value)
            {
                let client_num = hidden_client_number(world, args.get(1));
                runtime(world).set_object_field(id, "hide_on_client", Value::Int(client_num));
            }
        },
    );
    entity_methods!(registry, result;
        "showonclient" set => |world, receiver, _| @[id = entity_id] runtime(world).set_object_field(id, "hide_on_client", Value::Int(-1)),
        "setlightcolor" set => |world, receiver, args| @[id = entity_id] {
            let color = vector(args, 0)?;
            runtime(world).set_object_field(id, "light_color", Value::Vector(color));
        },
        "getlightcolor" => |world, receiver, _| @[id = entity_id] {
            match players::entity_field(world, id, "light_color") {
                Value::Vector(v) => Ok(Value::Vector(v)),
                _ => Ok(Value::Vector([1.0, 1.0, 1.0])),
            }
        },
        "setlightfovrange" set => |world, receiver, args| @[id = entity_id] {
            let fov = float(args, 0)?;
            let range = if args.len() > 1 {
                float(args, 1)?
            } else {
                1000.0
            };
            runtime(world).set_object_field(id, "light_fov", Value::Float(fov));
            runtime(world).set_object_field(id, "light_range", Value::Float(range));
        },
        "getattachpos" => |world, receiver, _| @[id = entity_id] Ok(players::entity_field(world, id, "origin")),
        "setsoundblend" => |_, _, _| Ok(Value::Undefined),
    );
    engine_fns!(registry, result;
        "kill" => |_world, _args| Ok(Value::Undefined),
    );
    macro_rules! debug_vector {
        ($($name:literal => $key:literal),* $(,)?) => {$(
            registry.register(Function, $name, |world, _, args| {
                if let Ok(v) = vector(args, 0) {
                    super::iw4::set_dvar(world, $key, &format!("{} {} {}", v[0], v[1], v[2]));
                }
                Ok(Value::Undefined)
            });
        )*};
    }
    debug_vector!("setdebugangles" => "debug_angles", "setdebugorigin" => "debug_origin");
    for name in ["logprint", "logstring"] {
        registry.register(Function, name, |_, _, args| {
            diag::info!(Sim, "gsc log: {}", string(args, 0)?.trim_end());
            Ok(Value::Undefined)
        });
    }
    engine_fns!(registry, result;
        "exitlevel" => |world, _| {
            let state = runtime(world);
            if std::mem::replace(&mut state.finished, true) {
                return Err("exitlevel already called".into());
            }
            state.exit_level = true;

            signal(world, EXIT_LEVEL)
        },
        "map_restart" set => |world, args| {
            let persist = !args.is_empty() && int(args, 0)? != 0;
            runtime(world).request_round_restart(persist)?;
        },
    );
    use super::super::match_data::Scope;
    engine_fns!(registry, result;
        "setmatchdatadef" => |world, args| bind_match_data(world, Scope::Match, args),
        "setclientmatchdatadef" => |world, args| bind_match_data(world, Scope::Client, args),
        "setmatchdata" => |world, args| world.match_script.match_data.set(Scope::Match, args),
        "getmatchdata" => |world, args| world.match_script.match_data.get(Scope::Match, args),
        "setclientmatchdata" => |world, args| world.match_script.match_data.set(Scope::Client, args),
        "getclientmatchdata" => |world, args| world.match_script.match_data.get(Scope::Client, args),
    );
}

fn register_level(registry: &mut NativeRegistry) {
    use Namespace::Function;

    engine_fns!(registry, result;
        "kick" set => |world, args| {
            if !(1..=2).contains(&args.len()) {
                return Err("Kick expects a client number and optional reason".into());
            }
            if !float(args, 0)?.is_finite() {
                return Err("Kick client number must be finite".into());
            }
            let number = int(args, 0)?;
            let client = u32::try_from(number).map_err(|_| "no client with that number")?;
            if world.client_meta(crate::ClientId(client)).is_none() {
                return Err("no client with that number".into());
            }
            let reason = optional(args, 1, string)?.unwrap_or_else(|| "EXE_PLAYERKICKED".into());
            if reason.is_empty() || reason.len() > 256 || reason.chars().any(char::is_control) {
                return Err("Kick reason must be 1–256 bytes without control characters".into());
            }
            let runtime = runtime(world);
            runtime.kicks.entry(client).or_insert(reason);
            runtime.disconnects.insert(client);
        },
        "soundexists" => |world, args| {
            let name = string(args, 0)?;
            match world.script_sound_exists(&name) {
                Some(exists) => Ok(Value::Int(i32::from(exists))),
                None => crate::script::host::registry::unavailable(
                    world,
                    "soundexists",
                    "sound alias catalog is not installed",
                ),
            }
        },
    );

    for name in ["precacheturret", "precachevehicle", "precachefxteamthermal"] {
        registry.register(Function, name, |world, _, args| {
            precache(world, "asset", string(args, 0)?).map(Value::Int)
        });
    }
    fn entity(
        world: &mut World,
        args: &[Value],
        origin_at: usize,
        orient_at: usize,
        repeat_ms: i32,
        cull_distance: f32,
    ) -> Result<Value, String> {
        let mut name = name(world, int(args, 0)?)?;
        let mut origin = vector(args, origin_at)?;
        let mut forward = optional(args, orient_at, vector)?.unwrap_or([0.0, 0.0, 1.0]);
        let mut up = optional(args, orient_at + 1, vector)?;
        if let Some((light, at)) = players::insertion_light(world, &name, origin) {
            name = light.to_owned();
            origin = at;
            forward = [0.0, 0.0, 1.0];
            up = Some([1.0, 0.0, 0.0]);
        }
        let forward = glam::Vec3::from_array(forward)
            .try_normalize()
            .ok_or("effect forward vector is zero")?;
        let up = match up {
            Some(up) => {
                let up = glam::Vec3::from_array(up);
                (up - forward * up.dot(forward))
                    .try_normalize()
                    .ok_or("effect up vector is parallel to forward")?
            }
            None => forward.any_orthonormal_vector(),
        };
        let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
        let runtime = runtime(world);
        let id = runtime.create_entity(EntityKind::Fx, "fxentity")?;
        runtime.set_object_field(id, "origin", Value::Vector(origin));
        runtime.engine.effects.insert(
            id,
            super::super::entities::PersistentFx {
                name,
                origin,
                forward: forward.to_array(),
                up: up.to_array(),
                start_ms: (repeat_ms > 0).then_some(now),
                repeat_ms,
                cull_distance,
            },
        );
        Ok(Value::Object(id))
    }
    engine_fns!(registry, result;
        "spawnfx" => |world, args| entity(world, args, 1, 2, 0, 0.0),
        "playloopedfx" => |world, args| {
            let repeat = float(args, 1)?;
            if repeat <= 0.0 {
                return Err("playloopedfx repeat delay must be positive".into());
            }
            let cull = optional(args, 3, float)?.unwrap_or(0.0);
            entity(world, args, 2, 4, (repeat * 1000.0) as i32, cull)
        },
        "triggerfx" set => |world, args| {
            let id = entity_id(world, arg(args, 0)?)?;
            let delay = optional(args, 1, float)?.unwrap_or(0.0);
            let now = crate::level_time_ms(world.step_request.as_ref().expect("step_request").tick);
            let runtime = runtime(world);
            let fx = runtime
                .engine
                .effects
                .get_mut(&id)
                .ok_or("triggerfx expects an effect entity")?;
            fx.start_ms = Some(now + (delay * 1000.0) as i32);
        },
    );
    entity_methods!(registry, result;
        "usetriggerrequirelookat" set => |world, receiver, _| @[id = entity_id] runtime(world).require_look_at.insert(id),
    );
    macro_rules! presented {
        ($($name:literal),* $(,)?) => {$(
            registry.register(Function, $name, |world, _, args| {
                runtime(world).presented.insert($name, args.to_vec());
                Ok(Value::Undefined)
            });
        )*};
    }
    registry.register(Function, "earthquake", super::scene_effects::earthquake);
    registry.register(
        Function,
        "setslowmotion",
        super::scene_effects::set_slow_motion,
    );
    presented!["obituary", "playfxontagforclients", "setclientnamemode",];
    macro_rules! unavailable {
        ($reason:literal: $($name:literal),* $(,)?) => {$(
            registry.register(Function, $name, |world, _, _| {
                super::super::registry::unavailable(world, $name, $reason)
            });
        )*};
    }
    unavailable!("no script match-data upload service is connected": "sendmatchdata", "sendclientmatchdata");
    unavailable!("IW4 lobby termination is not bound to the IW4L lobby lifecycle": "endlobby");
    unavailable!("IW4 party termination is not bound to the IW4L party lifecycle": "endparty");
}

fn glass_named(world: &mut World, name: &str) -> Result<Vec<u32>, String> {
    match &world.content().map().glass {
        asset_core::GlassContent::Prepared(glass) => Ok(glass.named(name).to_vec()),
        asset_core::GlassContent::Absent => Ok(Vec::new()),
        asset_core::GlassContent::Unsupported => Err("map family glass is unsupported".into()),
        asset_core::GlassContent::Invalid(error) => Err(error.clone()),
    }
}

fn glass_id(world: &mut World, args: &[Value], index: usize) -> Result<u32, String> {
    let id =
        u32::try_from(int(args, index)?).map_err(|_| "glass id must not be negative".to_owned())?;
    match &world.content().map().glass {
        asset_core::GlassContent::Prepared(glass) if (id as usize) < glass.panes().len() => Ok(id),
        asset_core::GlassContent::Prepared(_) | asset_core::GlassContent::Absent => {
            Err(format!("glass piece {id} is absent from map content"))
        }
        asset_core::GlassContent::Unsupported => Err("map family glass is unsupported".into()),
        asset_core::GlassContent::Invalid(error) => Err(error.clone()),
    }
}

fn register_glass(registry: &mut NativeRegistry) {
    engine_fns!(registry, result;
        "getglassarray" => |world, args| {
            let name = string(args, 0)?;
            let ids = glass_named(world, &name)?
                .into_iter()
                .map(|id| Value::Int(id as i32))
                .collect();
            new_array(world, ids)
        },
        "getglass" => |world, args| {
            let name = string(args, 0)?;
            Ok(glass_named(world, &name)?
                .first()
                .map_or(Value::Undefined, |&id| Value::Int(id as i32)))
        },
        "destroyglass" set => |world, args| {
            let id = glass_id(world, args, 0)?;
            let now = i32::try_from(players::now_ms(world)).unwrap_or(i32::MAX);
            world.world_objects_mut().script_destroy_glass(id, now);
        },
        "isglassdestroyed" => |world, args| {
            let id = glass_id(world, args, 0)?;
            let solid = world.world_objects().glass_is_solid(id);
            Ok(Value::Int(i32::from(!solid)))
        },
        "getglassorigin" => |world, args| {
            let id = glass_id(world, args, 0)?;
            Ok(world
                .world_objects()
                .glass_pane(id)
                .map_or(Value::Undefined, |pane| Value::Vector(pane.origin)))
        },
    );
}

fn register_weapon_facts(registry: &mut NativeRegistry) {
    use Namespace::Function;

    engine_fns!(registry, result;
        "isweapondetonationtimed" => |world, args| {
            let name = string(args, 0)?;
            let weapon = crate::script_player::weapon_named(&world, &name)?;
            Ok(Value::Int(
                world
                    .equipment_facts_for(weapon)
                    .is_some_and(|facts| facts.timed_detonation)
                    .into(),
            ))
        },
        "weaponhasthermalscope" => |world, args| {
            let name = string(args, 0)?;
            let weapon = world
                .weapon_index_by_script_name(&name)
                .filter(|&weapon| weapon != 0)
                .ok_or_else(|| format!("unknown weapon '{name}'"))?;
            Ok(Value::Int(world.weapon_has_thermal_scope(weapon).into()))
        },
    );
    macro_rules! facts {
        ($($name:literal => $field:ident, $convert:expr);* $(;)?) => {$(
            registry.register(Function, $name, |world, _, args| {
                let facts = weapon_facts(world, args)?;
                Ok(($convert)(facts.$field))
            });
        )*};
    }
    facts!(
        "weaponclass" => weap_class, |v| enum_name(WEAPON_CLASSES, v);
        "weapontype" => weap_type, |v| enum_name(WEAPON_TYPES, v);
        "weaponinventorytype" => inventory_type, |v| enum_name(INVENTORY_TYPES, v);
        "weaponclipsize" => clip_size, Value::Int;
        "weaponmaxammo" => max_ammo, Value::Int;
        "weaponfiretime" => fire_time_ms, |v| Value::Float(v as f32 / 1000.0);
        "weaponinheritsperks" => inherits_perks, |v: bool| Value::Int(v.into());
    );
    engine_fns!(registry, result;
        "weaponaltweaponname" => |world, args| {
            let alternate = weapon_facts(world, args)?.alternate_weapon;
            if alternate == 0 {
                return Ok(Value::string("none"));
            }
            Ok(Value::string(world.weapon_script_name(alternate)))
        },
    );
}

fn register_damage(registry: &mut NativeRegistry) {
    engine_fns!(registry, result;
        "isexplosivedamagemod" => |_, args| {
            let Value::String(name) = arg(args, 0)? else {
                return Err("damage MOD must be a string".into());
            };
            Ok(Value::Int(i32::from(matches!(
                &**name,
                "MOD_EXPLOSIVE_BULLET"
                    | "MOD_GRENADE"
                    | "MOD_GRENADE_SPLASH"
                    | "MOD_PROJECTILE"
                    | "MOD_PROJECTILE_SPLASH"
                    | "MOD_EXPLOSIVE"
            ))))
        },
    );

    engine_fns!(registry, result;
        "setplayerignoreradiusdamage" set => |world, args| {
            let ignore = int(args, 0)? != 0;
            runtime(world).engine.players_ignore_radius_damage = ignore;
        },
        "radiusdamage" => |world, args| radius_damage(world, None, args),
    );
    entity_methods!(registry, result;
        "radiusdamage" => |world, receiver, args| {
            let inflictor = runtime(world).presence_of(receiver);
            radius_damage(world, inflictor, args)
        },
    );
    engine_fns!(registry, result;
        "glassradiusdamage" set => |_, args| {
            vector(args, 0)?;
            float(args, 1)?;
            float(args, 2)?;
            float(args, 3)?;
        },
    );
}

fn register_refused(registry: &mut NativeRegistry) {
    use Namespace::{Function, Method};

    macro_rules! refused {
        ($namespace:ident: $($name:literal),* => $message:literal) => {$(
            registry.register($namespace, $name, |_, _, _| Err($message.into()));
        )*};
    }
    refused!(Function: "getanimlength", "animhasnotetrack", "getnotetracktimes"
        => "animation data is not loaded in the simulation");
    refused!(Function: "getweaponmodel", "getweaponhidetags"
        => "weapon models are not loaded in the simulation");
    refused!(Method: "getcorpseanim", "startragdoll" => "receiver is not a corpse");
    refused!(Method: "itemweaponsetammo" => "receiver is not a weapon item");
    refused!(Method: "allowjump", "allowspectateteam", "anyammoforweaponmodes", "attachshieldmodel",
        "attackbuttonpressed", "beginlocationselection", "buttonpressed", "cameralinkto",
        "cameraunlink", "canplayerplacesentry", "clearperks", "clientclaimtrigger",
        "clientreleasetrigger", "cloneplayer", "closeingamemenu", "closemenu", "closepopupmenu",
        "controlslinkto", "controlsunlink", "detachshieldmodel", "disableoffhandweapons",
        "disableusability", "disableweapons", "disableweaponswitch", "dropitem", "dropscavengerbag",
        "enableoffhandweapons", "enableusability", "enableweapons", "enableweaponswitch",
        "endlocationselection", "finishplayerdamage", "forceusehintoff", "forceusehinton",
        "fragbuttonpressed", "freezecontrols", "getcurrentprimaryweapon", "getcurrentweapon",
        "getguid", "getoffhandsecondaryclass", "getplayerangles", "getplayerdata", "getrestedtime",
        "getspectatingplayer", "getstance", "getthirdpersoncrosshairoffset", "getweaponammoclip",
        "getweaponammostock", "getweaponslistall", "getweaponslistexclusives",
        "getweaponslistitems", "getweaponslistoffhands", "getweaponslistprimaries", "getxuid",
        "givemaxammo", "givestartammo", "giveweapon", "hasperk", "hasweapon",
        "isfiringturret", "ishost", "isitemunlocked", "ismantling", "isonground",
        "isonladder", "isusingonlinedataoffline", "isusingturret", "kc_regweaponforfxremoval",
        "laststandrevive", "meleebuttonpressed", "moveshieldmodel", "notifyonplayercommand",
        "openmenu", "openpopupmenu", "pingplayer", "player_recoilscaleoff", "player_recoilscaleon",
        "playerads", "playerforcedeathanim", "playerhide", "playerlinkedoffsetenable",
        "playerlinkto", "playerlinkweaponviewtodelta", "playlocalsound", "predictstreampos",
        "radarjamoff", "radarjamon", "remotecamerasoundscapeoff", "resetspreadoverride", "sayall",
        "sayteam", "secondaryoffhandbuttonpressed", "setactionslot", "setblurforplayer",
        "setcarddisplayslot", "setcardicon", "setcardnameplate", "setcardtitle", "setclientdvar",
        "setclientdvars", "setdepthoffield", "setempjammed", "setmovespeedscale", "setnormalhealth",
        "setoffhandprimaryclass", "setoffhandsecondaryclass", "setperk", "setplayerangles",
        "setplayerdata", "setrank", "setrearviewrenderenabled", "setspawnweapon",
        "setspectatedefaults", "setspreadoverride", "setstance", "setviewmodel",
        "setweaponammoclip", "setweaponammostock", "setweaponhudiconoverride", "shellshock",
        "showhudsplash", "spawn", "startac130", "stopac130", "stoplocalsound", "stoprumble",
        "stopshellshock", "stunplayer", "suicide", "switchtoweapon", "takeallweapons",
        "takeweapon", "thermalvisionfofoverlayoff", "thermalvisionfofoverlayon",
        "thermalvisionoff", "thermalvisionon", "unsetperk", "updatedmscores", "updatescores",
        "usebuttonpressed", "viewkick", "visionsetmissilecamforplayer", "visionsetnakedforplayer",
        "visionsetthermalforplayer", "weaponlockfinalize", "weaponlockfree",
        "weaponlocknoclearance", "weaponlockstart", "weaponlocktargettooclose",
        "worldpointinreticle_circle"
        => "receiver is not a player");
}

pub const EXIT_LEVEL: &str = "engine:exitlevel";
pub const MAP_RESTART: &str = "engine:map_restart";
