use super::super::args::string;
use crate::script::{Namespace::Function, NativeRegistry, Value};

pub(crate) fn register(registry: &mut NativeRegistry) {
    registry.register(Function, "getcommandfromkey", |world, _, args| {
        let key = string(args, 0)?;
        Ok(Value::string(
            world.local_key_bindings.command_for_key(&key),
        ))
    });
    registry.register(Function, "getkeybinding", |world, _, args| {
        let command = string(args, 0)?;
        let keys = world.local_key_bindings.keys_for_command(&command);
        let first = keys.first().map_or_else(
            || "KEY_UNBOUND".into(),
            |&key| crate::local_input::key_label(key),
        );
        let second = keys
            .get(1)
            .map_or_else(String::new, |&key| crate::local_input::key_label(key));
        let count = keys.len() as i32;
        super::engine::keyed_array(
            world,
            vec![
                ("key1", Value::LocalizedString(first.into())),
                ("key2", Value::LocalizedString(second.into())),
                ("count", Value::Int(count)),
            ],
        )
    });
}
