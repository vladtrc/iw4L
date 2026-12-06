use crate::SimWorld as World;
use std::collections::BTreeMap;

use crate::script::host::natives;
use crate::script::{Namespace, Value};

pub type Native = fn(&mut World, &Value, &[Value]) -> Result<Value, String>;

#[derive(Clone)]
pub struct NativeRegistry(BTreeMap<Namespace, BTreeMap<String, Native>>);
impl Default for NativeRegistry {
    fn default() -> Self {
        let mut registry = Self(BTreeMap::new());
        registry.register(Namespace::Function, "isdefined", |world, _, args| {
            if args.len() != 1 {
                return Err("isdefined expects one argument".into());
            }
            let defined = match &args[0] {
                Value::Undefined => false,
                Value::Object(id) => {
                    let runtime = &world.round_script;
                    runtime.script_is_defined(id)
                }
                _ => true,
            };
            Ok(Value::Int(i32::from(defined)))
        });
        registry.register(Namespace::Function, "gettime", |world, _, args| {
            if !args.is_empty() {
                return Err("gettime expects no arguments".into());
            }
            let tick = world
                .step_request
                .as_ref()
                .map_or(crate::Tick(0), |request| request.tick);
            let ms = u64::from(tick.0) * u64::from(crate::MATCH_TICK_MS);
            i32::try_from(ms)
                .map(Value::Int)
                .map_err(|_| "gettime overflow".into())
        });
        registry.register(Namespace::Function, "spawnstruct", |world, _, args| {
            if !args.is_empty() {
                return Err("spawnstruct expects no arguments".into());
            }
            let runtime = &mut world.round_script;
            let id = runtime.next_object;
            runtime.next_object = id.checked_add(1).ok_or("object identifier exhausted")?;
            runtime.objects.insert(id, BTreeMap::new());
            Ok(Value::Object(id))
        });
        natives::iw4::register(&mut registry);
        natives::cinematic::register(&mut registry);
        super::audio::register(&mut registry);
        natives::math::register(&mut registry);
        super::path_nodes::register(&mut registry);
        super::spawners::register(&mut registry);
        super::sentients::register(&mut registry);
        super::actors::register(&mut registry);
        super::entity_damage::register(&mut registry);
        super::ai_events::register(&mut registry);
        super::drones::register(&mut registry);
        super::look_at::register(&mut registry);
        super::animations::register(&mut registry);
        natives::engine::register(&mut registry);
        natives::player::register(&mut registry);
        super::model_state::register(&mut registry);
        natives::skill::register(&mut registry);
        natives::local_profile::register(&mut registry);
        natives::local_input::register(&mut registry);
        super::objectives::register(&mut registry);
        super::weapons::register(&mut registry);
        super::vehicles::register(&mut registry);
        super::physics::register(&mut registry);
        super::controls::register(&mut registry);
        super::client_effects::register(&mut registry);
        super::guidance::register(&mut registry);
        super::turrets::register(&mut registry);
        super::triggers::register(&mut registry);
        super::spectators::register(&mut registry);
        registry
    }
}
impl NativeRegistry {
    pub fn validate_program(
        &self,
        program: &crate::script::Program,
    ) -> Result<(), crate::script::Fault> {
        let unbound = self.unbound_program(program);
        if unbound.is_empty() {
            return Ok(());
        }
        Err(crate::script::Fault::at(
            &crate::script::Location {
                module: "<runtime>".into(),
                function: "install".into(),
                line: 0,
                column: 0,
            },
            format!("{} unbound natives: {}", unbound.len(), unbound.join(" ")),
        ))
    }

    pub fn unbound_program<'a>(&self, program: &'a crate::script::Program) -> Vec<&'a str> {
        let mut unbound: Vec<_> = program
            .natives
            .iter()
            .filter(|builtin| self.get(builtin.namespace, builtin.name).is_none())
            .map(|builtin| builtin.name)
            .collect();
        unbound.sort_unstable();
        unbound
    }

    pub fn register(&mut self, namespace: Namespace, name: &str, native: Native) {
        self.0
            .entry(namespace)
            .or_default()
            .insert(name.to_ascii_lowercase(), native);
    }
    pub(crate) fn get(&self, namespace: Namespace, name: &str) -> Option<Native> {
        self.0.get(&namespace)?.get(name).copied()
    }
}

pub(crate) fn unavailable(
    world: &mut World,
    name: &'static str,
    reason: &str,
) -> Result<Value, String> {
    let runtime = &mut world.round_script;
    let calls = runtime.unsupported.entry(name).or_default();
    *calls = calls.saturating_add(1);
    Err(format!("unavailable: {reason}"))
}

// Registration tables for native functions and methods.
// A row marked `set` returns Undefined after its body succeeds.
// An optional @[id = resolver] performs the receiver lookup before the body.
macro_rules! native_result {
    ($body:expr) => {
        $body
    };
    ($body:expr, set) => {{
        $body;
        Ok(crate::script::Value::Undefined)
    }};
}
pub(crate) use native_result;

macro_rules! entity_methods {
    ($registry:expr, result; $($name:literal $($mode:ident)? => |$world:tt, $receiver:tt, $args:pat_param| $(@[$id:ident = $resolve:path])? $body:expr),* $(,)?) => {
        $($registry.register(crate::script::Namespace::Method, $name, |$world, $receiver, $args| {
            $(let $id = $resolve($world, $receiver)?;)?
            crate::script::host::registry::native_result!($body $(, $mode)?)
        });)*
    };
    ($registry:expr, set; $($name:literal => |$world:pat_param, $receiver:pat_param, $args:pat_param| $body:expr),* $(,)?) => {
        $($registry.register(crate::script::Namespace::Method, $name, |$world, $receiver, $args| {
            $body;
            Ok(crate::script::Value::Undefined)
        });)*
    };
}
macro_rules! engine_fns {
    ($registry:expr, result; $($name:literal $($mode:ident)? => |$world:pat_param, $args:pat_param| $body:expr),* $(,)?) => {
        $($registry.register(crate::script::Namespace::Function, $name, |$world, _, $args| {
            crate::script::host::registry::native_result!($body $(, $mode)?)
        });)*
    };
    ($registry:expr, set; $($name:literal => |$world:pat_param, $args:pat_param| $body:expr),* $(,)?) => {
        $($registry.register(crate::script::Namespace::Function, $name, |$world, _, $args| {
            $body;
            Ok(crate::script::Value::Undefined)
        });)*
    };
}
pub(crate) use {engine_fns, entity_methods};

macro_rules! native_rows {
    ($registry:expr; $($namespace:path, $name:literal => $native:expr),* $(,)?) => {
        $($registry.register($namespace, $name, $native);)*
    };
}
pub(crate) use native_rows;
